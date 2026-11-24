import CoreBluetooth
import Foundation
import HuaweiWatchMacBT
import IOBluetooth

/// IOBluetooth implementation of `BluetoothBackend`.
///
/// Port of the transport and discovery calls in
/// `macos/Sources/HuaweiWatchMacBT/BluetoothClient.swift`. Receive, write and close events come
/// from the session's IOBluetooth callbacks; this backend owns no polling. No Huawei protocol
/// knowledge lives here: it moves bytes and connection state only.
///
/// Threading: the helper opens the RFCOMM channel on its owner thread and runs the only run loop
/// there; `IOBluetoothRFCOMMChannel` is an `NSPortDelegate`/`NSStreamDelegate` whose data-available
/// port is serviced by that loop (local SDK `IOBluetoothRFCOMMChannel.h`). The SDK headers document
/// the delegate methods and that an async open does not complete until the channel's data listener
/// is registered, but do not state a callback thread. This backend therefore assumes, as the
/// existing live path does, that delegate callbacks arrive on that owner thread and does not hop;
/// if that assumption ever fails, callbacks must be enqueued in order (after copying borrowed data)
/// and the queue woken, never mutated from the callback thread.
final class IOBluetoothBackend: BluetoothBackend {
    private var session: HuaweiBluetoothSession?
    /// Incremented for every open and close. Callbacks from an earlier session compare stale and
    /// are ignored, so a late data/close event cannot act on the session that replaced it.
    private var generation = 0

    var onData: ((Data) -> Void)?
    var onClosed: ((HelperBackendClose) -> Void)?
    private(set) var lastWriteStatistics: HelperWriteStatistics?

    var isOpen: Bool {
        session?.isOpen == true
    }

    /// Port of `BluetoothClient.diagnose` (BluetoothClient.swift); reads only state macOS already
    /// holds, never radio traffic.
    func diagnose(address: String) -> [String: Any] {
        BluetoothClient.diagnose(address: address)
    }

    /// Port of `BluetoothClient.listPairedDevices`; `IOBluetoothDevice.pairedDevices()` is the
    /// Classic pairing list, so every entry reports `kind: classic`.
    func pairedDevices() throws -> [HelperDevice] {
        BluetoothClient.listPairedDevices().map(Self.helperDevice)
    }

    /// Port of `BluetoothClient.scan` (InquiryScanner).
    func scan(timeout: TimeInterval) throws -> [HelperDevice] {
        do {
            return try BluetoothClient.scan(timeout: timeout).devices.map(Self.helperDevice)
        } catch {
            throw Self.backendError(for: error)
        }
    }

    /// Lists the SDP records macOS holds for the device. A cached record set is used as-is (the
    /// Fit 4 documented quirk: a fresh SDP query from this process may never complete); only an
    /// empty cache triggers the all-services query, which is polled to its timeout.
    ///
    /// Port of the cached-first policy in `HuaweiBluetoothSession.discoverHuaweiRFCOMMChannel`
    /// plus `IOBluetoothDevice.services`.
    func services(address: String, timeout: TimeInterval) throws -> [HelperService] {
        do {
            let device = try BluetoothClient.resolveDevice(address)
            try Self.ensureServicesCached(device: device, timeout: timeout)
            let records = (device.services as? [IOBluetoothSDPServiceRecord]) ?? []
            return records.flatMap(Self.helperServices)
        } catch {
            throw Self.backendError(for: error)
        }
    }

    /// Opens the RFCOMM channel and reports its MTU.
    ///
    /// Port of `BluetoothClient.openSession` / `HuaweiBluetoothSession.connect`. A supplied
    /// `channel` skips SDP; otherwise the Huawei UUID keeps the CLI's cached-first discovery and
    /// any other UUID uses the same cached-first discovery for that service.
    func open(address: String, serviceUUIDBytes: [UInt8], channel: UInt8?, timeout: TimeInterval) throws -> Int {
        guard session == nil else { throw HelperBackendError.busy }
        var opened: HuaweiBluetoothSession?
        do {
            let device = try BluetoothClient.resolveDevice(address)
            let session = HuaweiBluetoothSession(device: device, timeout: timeout)
            opened = session
            if let channel {
                try session.connect(usingChannelID: channel)
            } else if serviceUUIDBytes == BluetoothClient.huaweiServiceUUIDBytes {
                try session.connect()
            } else {
                let channelID = try session.discoverRFCOMMChannel(serviceUUIDBytes: serviceUUIDBytes)
                try session.connect(usingChannelID: channelID)
            }
            guard let mtu = session.currentMTU, mtu > 0 else {
                throw HelperBackendError.openFailed
            }
            // A receive bound was exceeded before the open result. Fail the open and discard the
            // buffered bytes instead of delivering a partial stream.
            if let failure = session.pendingReceiveFailure {
                throw Self.backendError(for: failure)
            }
            self.session = session
            generation += 1
            return Int(mtu)
        } catch {
            opened?.close()
            throw Self.backendError(for: error)
        }
    }

    /// Flushes bytes that arrived while the open was completing. The engine calls this only after
    /// it has written the successful `open` result, preserving result-before-data ordering.
    func startStreaming() {
        guard let session else { return }
        let generation = generation
        session.startStreaming(
            onData: { [weak self] data in
                guard let self, self.generation == generation, self.session != nil else { return }
                self.onData?(data)
            },
            onClosed: { [weak self] reason in
                guard let self, self.generation == generation, self.session != nil else { return }
                self.session = nil
                self.onClosed?(Self.closeEvent(for: reason))
            }
        )
    }

    func write(
        _ data: Data,
        timeout: TimeInterval,
        completion: @escaping (Result<Void, HelperBackendError>) -> Void
    ) {
        lastWriteStatistics = nil
        guard let session, session.isOpen else {
            completion(.failure(.notOpen))
            return
        }
        session.write(data, timeout: timeout) { result in
            switch result {
            case .success:
                if let statistics = session.lastWriteStatistics {
                    self.lastWriteStatistics = HelperWriteStatistics(
                        fragmentDuration: statistics.fragmentDuration,
                        fragments: statistics.fragments
                    )
                }
                completion(.success(()))
            case .failure(let error):
                completion(.failure(Self.backendError(for: error)))
            }
        }
    }

    func close() {
        generation += 1
        let current = session
        session = nil
        current?.close()
    }

    // MARK: - Mapping

    private static func helperDevice(_ info: BluetoothDeviceInfo) -> HelperDevice {
        HelperDevice(address: info.address, name: info.name, kind: .classic)
    }

    /// One entry per service UUID the record carries, all sharing its name and RFCOMM channel.
    ///
    /// A record's ServiceClassIDList (attribute 0x0001) can list several UUIDs, and the Fit 4's
    /// "Private COM" record does not list the Huawei UUID first. The Swift CLI finds that record
    /// with `getServiceRecord(for:)`, which matches any UUID in the record, so the Huawei UUID is
    /// added whenever `hasService(from:)` matches it, even if it is not in attribute 0x0001.
    private static func helperServices(_ record: IOBluetoothSDPServiceRecord) -> [HelperService] {
        var uuids = serviceClassUUIDStrings(record)
        let huawei = IOBluetoothSDPUUID(data: Data(BluetoothClient.huaweiServiceUUIDBytes))
        if let huaweiString = uuidString(from: Data(BluetoothClient.huaweiServiceUUIDBytes)),
           !uuids.contains(huaweiString),
           record.hasService(from: [huawei]) {
            uuids.append(huaweiString)
        }
        guard !uuids.isEmpty else { return [] }
        var channel: BluetoothRFCOMMChannelID = 0
        let rfcommChannel: UInt8? = record.getRFCOMMChannelID(&channel) == kIOReturnSuccess
            ? UInt8(channel)
            : nil
        let name = record.getServiceName()
        return uuids.map {
            HelperService(uuid: $0, name: name?.isEmpty == false ? name : nil, rfcommChannel: rfcommChannel)
        }
    }

    /// Every UUID of SDP attribute 0x0001 ("ServiceClassIDList"), in order, without duplicates.
    private static func serviceClassUUIDStrings(_ record: IOBluetoothSDPServiceRecord) -> [String] {
        guard let attribute = record.getAttributeDataElement(0x0001),
              let elements = attribute.getArrayValue() as? [IOBluetoothSDPDataElement] else {
            return []
        }
        var result: [String] = []
        for element in elements {
            if let uuid = element.getUUIDValue(),
               let text = uuidString(from: Data(referencing: uuid)),
               !result.contains(text) {
                result.append(text)
            }
        }
        return result
    }

    /// Formats a 16/32/128-bit SDP UUID as the canonical 128-bit text form; 16- and 32-bit
    /// values are expanded onto the Bluetooth base UUID.
    static func uuidString(from data: Data) -> String? {
        let bytes: [UInt8]
        switch data.count {
        case 16:
            bytes = Array(data)
        case 4:
            bytes = Array(data) + [0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb]
        case 2:
            bytes = [0x00, 0x00] + Array(data)
                + [0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb]
        default:
            return nil
        }
        func group(_ range: Range<Int>) -> String {
            bytes[range].map { String(format: "%02X", $0) }.joined()
        }
        return "\(group(0..<4))-\(group(4..<6))-\(group(6..<8))-\(group(8..<10))-\(group(10..<16))"
    }

    /// Waits, running the main run loop, for the all-services SDP query to populate the cache.
    private static func ensureServicesCached(device: IOBluetoothDevice, timeout: TimeInterval) throws {
        if !cachedRecords(device).isEmpty { return }

        let status = device.performSDPQuery(nil as Any?)
        guard status == kIOReturnSuccess else {
            throw BluetoothClientError.operation("SDP query", status)
        }
        let deadline = ProcessInfo.processInfo.systemUptime + timeout
        while ProcessInfo.processInfo.systemUptime < deadline {
            if !cachedRecords(device).isEmpty { return }
            _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.05))
        }
        if !cachedRecords(device).isEmpty { return }
        throw BluetoothClientError.timeout("waiting for the SDP query")
    }

    private static func cachedRecords(_ device: IOBluetoothDevice) -> [IOBluetoothSDPServiceRecord] {
        (device.services as? [IOBluetoothSDPServiceRecord]) ?? []
    }

    /// Maps the session's close reason onto the protocol's event vocabulary.
    static func closeEvent(for reason: HuaweiSessionCloseReason) -> HelperBackendClose {
        switch reason {
        case .remote:
            return .remote
        case .error(let error):
            return .error(backendError(for: error).code)
        case .writeFailure(let error):
            return .writeFailure(backendError(for: error).code)
        }
    }

    /// Maps `BluetoothClientError` (BluetoothClient.swift) onto the protocol's error codes.
    static func backendError(for error: Error) -> HelperBackendError {
        if let error = error as? HelperBackendError { return error }
        guard let error = error as? BluetoothClientError else { return .io }
        switch error {
        case .bluetoothUnavailable:
            return authorizationDenied() ? .permissionDenied : .io
        case .deviceNotFound:
            return .notFound
        case .timeout, .sdpCallbackTimeout:
            return .timeout
        case .sdpQueryStartFailed, .sdpQueryFailed, .serviceNotFound:
            return .sdpFailed
        case .channelClosed:
            return .closed
        case .operation(let operation, _):
            return operation == "RFCOMM connection" ? .openFailed : .io
        case .responseNotReceived, .tooManyUnmatchedMessages:
            return .io
        }
    }

    private static func authorizationDenied() -> Bool {
        switch CBManager.authorization {
        case .denied, .restricted:
            return true
        default:
            return false
        }
    }
}

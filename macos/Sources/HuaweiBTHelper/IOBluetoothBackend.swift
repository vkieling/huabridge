import CoreBluetooth
import Foundation
import HuaweiWatchMacBT
import IOBluetooth

/// IOBluetooth implementation of `BluetoothBackend`.
///
/// Port of the transport and discovery calls in
/// `macos/Sources/HuaweiWatchMacBT/BluetoothClient.swift` and the run-loop pumping in
/// `HuaweiBluetoothSession.read(until:)`. No Huawei protocol knowledge lives here: it moves bytes
/// and connection state only.
final class IOBluetoothBackend: BluetoothBackend {
    private var session: HuaweiBluetoothSession?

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
            return records.compactMap(Self.helperService)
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
        do {
            let device = try BluetoothClient.resolveDevice(address)
            let session = HuaweiBluetoothSession(device: device, timeout: timeout)
            if let channel {
                try session.connect(usingChannelID: channel)
            } else if serviceUUIDBytes == BluetoothClient.huaweiServiceUUIDBytes {
                try session.connect()
            } else {
                let channelID = try session.discoverRFCOMMChannel(serviceUUIDBytes: serviceUUIDBytes)
                try session.connect(usingChannelID: channelID)
            }
            guard let mtu = session.currentMTU, mtu > 0 else {
                session.close()
                throw HelperBackendError.openFailed
            }
            self.session = session
            return Int(mtu)
        } catch {
            throw Self.backendError(for: error)
        }
    }

    /// Port of `HuaweiBluetoothSession.write(_:until:)`.
    func write(_ data: Data, timeout: TimeInterval) throws {
        guard let session, session.isOpen else { throw HelperBackendError.notOpen }
        do {
            try session.write(data, until: ProcessInfo.processInfo.systemUptime + timeout)
        } catch {
            throw Self.backendError(for: error)
        }
    }

    /// Port of `HuaweiBluetoothSession.read(until:)`; the caller supplies the 50 ms deadline.
    func read(until deadline: TimeInterval) throws -> Data? {
        guard let session else { throw HelperBackendError.notOpen }
        do {
            return try session.read(until: deadline)
        } catch {
            throw Self.backendError(for: error)
        }
    }

    func close() {
        session?.close()
        session = nil
    }

    // MARK: - Mapping

    private static func helperDevice(_ info: BluetoothDeviceInfo) -> HelperDevice {
        HelperDevice(address: info.address, name: info.name, kind: .classic)
    }

    private static func helperService(_ record: IOBluetoothSDPServiceRecord) -> HelperService? {
        guard let uuid = primaryUUIDString(record) else { return nil }
        var channel: BluetoothRFCOMMChannelID = 0
        let rfcommChannel: UInt8? = record.getRFCOMMChannelID(&channel) == kIOReturnSuccess
            ? UInt8(channel)
            : nil
        let name = record.getServiceName()
        return HelperService(
            uuid: uuid,
            name: name?.isEmpty == false ? name : nil,
            rfcommChannel: rfcommChannel
        )
    }

    /// The first UUID of SDP attribute 0x0001 ("ServiceClassIDList").
    private static func primaryUUIDString(_ record: IOBluetoothSDPServiceRecord) -> String? {
        guard let attribute = record.getAttributeDataElement(0x0001),
              let elements = attribute.getArrayValue() as? [IOBluetoothSDPDataElement] else {
            return nil
        }
        for element in elements {
            if let uuid = element.getUUIDValue() {
                return uuidString(from: Data(referencing: uuid))
            }
        }
        return nil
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

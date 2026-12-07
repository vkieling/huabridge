import Foundation
import IOBluetooth
import CoreBluetooth

public enum BluetoothClientError: Error, LocalizedError, Equatable {
    case bluetoothUnavailable
    case deviceNotFound(String)
    case timeout(String)
    case operation(String, IOReturn)
    case sdpQueryStartFailed(IOReturn)
    case sdpCallbackTimeout(timeout: TimeInterval, basebandConnectedBefore: Bool, basebandConnectedAfter: Bool)
    case sdpQueryFailed(IOReturn)
    case serviceNotFound
    case channelClosed
    case responseNotReceived
    case tooManyUnmatchedMessages
    case pairingNeedsPin
    case pairingFailed(IOReturn)

    public var errorDescription: String? {
        switch self {
        case .bluetoothUnavailable:
            return "No powered-on Bluetooth controller is available. Check macOS Bluetooth settings."
        case .deviceNotFound(let address):
            return "No macOS Bluetooth device object is available for \(address). Pair/discoverability may be required."
        case .timeout(let stage): return "Timed out while \(stage)."
        case .operation(let operation, let code):
            return String(format: "%@ failed with IOReturn 0x%08x.", operation, UInt32(bitPattern: code))
        case .sdpQueryStartFailed(let code):
            return String(format: "Could not start the Huawei-service SDP query (IOReturn 0x%08x).", UInt32(bitPattern: code))
        case .sdpCallbackTimeout(let timeout, let basebandConnectedBefore, let basebandConnectedAfter):
            return String(
                format: "The Huawei-service SDP query started, but macOS did not deliver its completion callback within %.1f seconds (IOBluetooth baseband connected before/after: %@/%@).",
                timeout,
                basebandConnectedBefore ? "yes" : "no",
                basebandConnectedAfter ? "yes" : "no"
            )
        case .sdpQueryFailed(let code):
            return String(format: "The Huawei-service SDP query completed with IOReturn 0x%08x.", UInt32(bitPattern: code))
        case .serviceNotFound:
            return "The SDP query completed successfully, but the Huawei RFCOMM service UUID was not present in the device's SDP records."
        case .channelClosed:
            return "The watch closed the RFCOMM channel before returning a response."
        case .responseNotReceived:
            return "No valid link-parameters response was received. No authentication was attempted."
        case .tooManyUnmatchedMessages:
            return "The watch sent too many unmatched Huawei messages; the session was stopped safely."
        case .pairingNeedsPin:
            // A PIN is entered on the host, and this helper has no UI to ask for one.
            return "The watch asked for a PIN; this pairing mode is not supported"
        case .pairingFailed(let code):
            return String(
                format: "macOS Bluetooth pairing failed with IOReturn 0x%08x. Accept the confirmation on the watch; if it still fails, the watch may only accept one bonded device.",
                UInt32(bitPattern: code)
            )
        }
    }
}

public struct BluetoothDeviceInfo {
    public let name: String
    public let address: String
    public let paired: Bool

    public var json: [String: Any] {
        ["name": name, "address": address, "paired": paired]
    }
}

public struct BluetoothScanResult {
    public let devices: [BluetoothDeviceInfo]
    public let timedOut: Bool
}

/// What an explicit bond actually did.
public enum BondOutcome: Equatable {
    /// macOS already held the device as paired; no radio traffic was needed.
    case alreadyPaired
    /// macOS bonded with the device during this call.
    case paired
}

public enum BluetoothClient {
    public static let huaweiServiceUUID = "82FF3820-8411-400C-B85A-55BDB32CF060"

    public static func controllerStatus() -> (available: Bool, state: String) {
        guard let controller = IOBluetoothHostController.default() else {
            return (false, "unavailable")
        }
        let poweredOn = controller.powerState == kBluetoothHCIPowerStateON
        return (poweredOn, poweredOn ? "on" : "off")
    }

    public static func pairedDevices() -> [IOBluetoothDevice] {
        (IOBluetoothDevice.pairedDevices() as? [IOBluetoothDevice]) ?? []
    }

    public static func listPairedDevices() -> [BluetoothDeviceInfo] {
        pairedDevices().map(deviceInfo).sorted {
            $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending
        }
    }

    public static func scan(timeout: TimeInterval) throws -> BluetoothScanResult {
        try requireBluetooth()
        let scanner = InquiryScanner(timeout: timeout)
        let result = try scanner.scan()
        return BluetoothScanResult(
            devices: result.devices.map(deviceInfo).sorted {
                $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending
            },
            timedOut: result.timedOut
        )
    }

    /// Bonds with the device through IOBluetooth, before any RFCOMM open.
    ///
    /// Opening RFCOMM on a device macOS has never paired makes IOBluetooth run its own SSP pairing,
    /// and nobody in this process answers the host side of the numeric comparison: the watch then
    /// reports "pairing failed" and the open times out. `pair` calls this first so the bond is an
    /// explicit step whose failure carries an IOReturn. The user confirms on the watch; this side
    /// only accepts the confirmation it is asked about.
    public static func bond(address: String, timeout: TimeInterval) throws -> BondOutcome {
        try requireBluetooth()
        let device = try resolveDevice(address)
        // A paired device needs no radio traffic, and re-pairing it would disturb the bond.
        if device.isPaired() { return .alreadyPaired }
        let attempt = ExplicitBond()
        return try attempt.bond(device: device, timeout: timeout)
    }

    public static func queryService(address: String, timeout: TimeInterval) throws -> (device: IOBluetoothDevice, channelID: BluetoothRFCOMMChannelID) {
        try requireBluetooth()
        let device = try resolveDevice(address)
        let client = HuaweiBluetoothSession(device: device, timeout: timeout)
        let channelID = try client.discoverHuaweiRFCOMMChannel()
        return (device, channelID)
    }

    public static func openSession(address: String, timeout: TimeInterval) throws -> HuaweiBluetoothSession {
        try requireBluetooth()
        let device = try resolveDevice(address)
        let session = HuaweiBluetoothSession(device: device, timeout: timeout)
        try session.connect()
        return session
    }

    /// Radio-free diagnostics: reads only state macOS already holds for this process.
    public static func diagnose(address: String) -> [String: Any] {
        let normalized = normalizeAddress(address)
        let paired = pairedDevices()
        let pairedMatch = paired.first { normalizeAddress($0.addressString ?? "") == normalized }
        var result: [String: Any] = [
            "bluetoothAuthorization": bluetoothAuthorizationDescription(),
            "controllerPowered": controllerStatus().available,
            "pairedDeviceCount": paired.count,
            "foundInPairedDevices": pairedMatch != nil,
        ]
        guard let device = pairedMatch ?? IOBluetoothDevice(addressString: normalized) else {
            result["deviceObject"] = false
            return result
        }
        result["deviceObject"] = true
        result["isPaired"] = device.isPaired()
        result["isConnected"] = device.isConnected()
        result["classOfDevice"] = String(format: "0x%06x", device.classOfDevice)
        if let last = device.getLastServicesUpdate() { result["lastServicesUpdate"] = ISO8601DateFormatter().string(from: last) }
        let services = (device.services as? [IOBluetoothSDPServiceRecord]) ?? []
        result["cachedServiceCount"] = services.count
        result["cachedServiceNames"] = services.compactMap { $0.getServiceName() }
        let uuid = IOBluetoothSDPUUID(data: Data(huaweiServiceUUIDBytes))
        if let record = device.getServiceRecord(for: uuid) {
            var channel: BluetoothRFCOMMChannelID = 0
            let status = record.getRFCOMMChannelID(&channel)
            result["cachedHuaweiRecord"] = true
            result["cachedHuaweiRFCOMMChannel"] = status == kIOReturnSuccess ? Int(channel) : NSNull()
        } else {
            result["cachedHuaweiRecord"] = false
        }
        return result
    }

    public static let huaweiServiceUUIDBytes: [UInt8] = [0x82, 0xff, 0x38, 0x20, 0x84, 0x11, 0x40, 0x0c, 0xb8, 0x5a, 0x55, 0xbd, 0xb3, 0x2c, 0xf0, 0x60]

    private static func bluetoothAuthorizationDescription() -> String {
        switch CBManager.authorization {
        case .allowedAlways: return "allowedAlways"
        case .denied: return "denied"
        case .restricted: return "restricted"
        case .notDetermined: return "notDetermined"
        @unknown default: return "unknown"
        }
    }

    public static func deviceInfo(_ device: IOBluetoothDevice) -> BluetoothDeviceInfo {
        BluetoothDeviceInfo(
            name: device.nameOrAddress ?? "Unknown device",
            address: canonicalAddress(device),
            paired: device.isPaired()
        )
    }

    private static func requireBluetooth() throws {
        guard controllerStatus().available else { throw BluetoothClientError.bluetoothUnavailable }
    }

    public static func resolveDevice(_ suppliedAddress: String) throws -> IOBluetoothDevice {
        let address = normalizeAddress(suppliedAddress)
        if let device = pairedDevices().first(where: { normalizeAddress($0.addressString ?? "") == address }) {
            return device
        }
        guard let device = IOBluetoothDevice(addressString: address) else {
            throw BluetoothClientError.deviceNotFound(suppliedAddress)
        }
        return device
    }

    private static func normalizeAddress(_ address: String) -> String {
        address
            .replacingOccurrences(of: "-", with: ":")
            .uppercased()
    }

    public static func canonicalAddress(_ device: IOBluetoothDevice) -> String {
        (device.addressString ?? "unknown")
            .replacingOccurrences(of: "-", with: ":")
            .uppercased()
    }
}

private final class InquiryScanner: NSObject {
    private let timeout: TimeInterval
    private var inquiry: IOBluetoothDeviceInquiry?
    private var completed = false
    private var completionError: IOReturn = kIOReturnSuccess
    private var found: [IOBluetoothDevice] = []

    public init(timeout: TimeInterval) {
        self.timeout = timeout
    }

    /// Stops at `timeout` and returns every device reported so far. macOS keeps an inquiry alive
    /// past its length while it resolves names, and may end it with an error after devices were
    /// already found; neither may discard them.
    public func scan() throws -> (devices: [IOBluetoothDevice], timedOut: Bool) {
        guard let inquiry = IOBluetoothDeviceInquiry(delegate: self) else {
            throw BluetoothClientError.operation("Creating Bluetooth inquiry", kIOReturnError)
        }
        self.inquiry = inquiry
        inquiry.inquiryLength = UInt8(max(1, min(255, Int(timeout / 1.28))))
        let startStatus = inquiry.start()
        guard startStatus == kIOReturnSuccess else {
            throw BluetoothClientError.operation("Bluetooth inquiry", startStatus)
        }

        let finished = runUntil(timeout: timeout) { self.completed }
        if !finished {
            _ = inquiry.stop()
            _ = runUntil(timeout: 1) { self.completed }
        }
        let devices = Self.unique(found + ((inquiry.foundDevices() as? [IOBluetoothDevice]) ?? []))
        if finished && completionError != kIOReturnSuccess && devices.isEmpty {
            throw BluetoothClientError.operation("Bluetooth inquiry", completionError)
        }
        return (devices, !finished)
    }

    private static func unique(_ devices: [IOBluetoothDevice]) -> [IOBluetoothDevice] {
        var seen = Set<String>()
        return devices.filter { seen.insert(BluetoothClient.canonicalAddress($0)).inserted }
    }

    @objc func deviceInquiryComplete(_ sender: IOBluetoothDeviceInquiry, error: IOReturn, aborted: Bool) {
        completionError = error
        completed = true
    }

    @objc func deviceInquiryDeviceFound(_ sender: IOBluetoothDeviceInquiry, device: IOBluetoothDevice) {
        found.append(device)
    }
}

/// One explicit `IOBluetoothDevicePair` attempt on the caller's run loop.
///
/// The numeric comparison value never leaves this class: `docs/helper-protocol.md` is a machine
/// interface with no way to show it to a person, and the user reads it on the watch anyway.
private final class ExplicitBond: NSObject, IOBluetoothDevicePairDelegate {
    private var finished = false
    private var completionError: IOReturn = kIOReturnSuccess
    private var pinRequested = false

    func bond(device: IOBluetoothDevice, timeout: TimeInterval) throws -> BondOutcome {
        guard let pair = IOBluetoothDevicePair(device: device) else {
            throw BluetoothClientError.operation("Creating a Bluetooth pairing object", kIOReturnError)
        }
        // `delegate` is weak, so this object stays alive as the caller's local until `bond` returns.
        pair.delegate = self
        let startStatus = pair.start()
        guard startStatus == kIOReturnSuccess else {
            throw BluetoothClientError.operation("Bluetooth pairing", startStatus)
        }

        guard runUntil(timeout: timeout, condition: { self.finished }) else {
            pair.stop()
            throw BluetoothClientError.timeout("pairing with the watch")
        }
        if pinRequested { throw BluetoothClientError.pairingNeedsPin }
        guard completionError == kIOReturnSuccess else {
            throw BluetoothClientError.pairingFailed(completionError)
        }
        return .paired
    }

    /// The user compares the number shown on the watch; this side is the host that must answer.
    @objc func devicePairingUserConfirmationRequest(
        _ sender: Any!,
        numericValue: BluetoothNumericValue
    ) {
        (sender as? IOBluetoothDevicePair)?.replyUserConfirmation(true)
    }

    /// A PIN would have to be typed here, and the helper has no UI. Stop and report a fixed error.
    @objc func devicePairingPINCodeRequest(_ sender: Any!) {
        pinRequested = true
        (sender as? IOBluetoothDevicePair)?.stop()
        finished = true
    }

    /// Same for a passkey: it is displayed on the watch and typed on the host, which nobody can do.
    @objc func devicePairingUserPasskeyNotification(_ sender: Any!, passkey: BluetoothPasskey) {
        pinRequested = true
        (sender as? IOBluetoothDevicePair)?.stop()
        finished = true
    }

    @objc func devicePairingFinished(_ sender: Any!, error: IOReturn) {
        completionError = error
        finished = true
    }
}

/// Why an event-driven session stopped delivering bytes.
public enum HuaweiSessionCloseReason: Equatable {
    /// The watch closed RFCOMM. `HelperEngine` maps this to `closed`/`remote`.
    case remote
    /// A receive-side limit or IOBluetooth callback failed; report an error before `closed`.
    case error(BluetoothClientError)
    /// A command was partially written. The stream may contain a prefix, so it is not reused;
    /// the write's own result already reports the failure, so only `closed`/`error` follows.
    case writeFailure(BluetoothClientError)
}

public final class HuaweiBluetoothSession: NSObject {
    private let device: IOBluetoothDevice
    private let timeout: TimeInterval
    private var connectionStarted = false
    private var isClosed = false
    private let sdpLifecycle = BluetoothSDPQueryLifecycle()
    private var sdpQueryStarted = false
    private var sdpDelegate: BluetoothSDPQueryDelegate?
    private var channelOpenCompleted = false
    private var channelOpenStatus: IOReturn = kIOReturnSuccess
    private var channel: IOBluetoothRFCOMMChannel?
    /// Data that arrived while `open`/`connect` was still running. Flushed only after the helper
    /// has emitted its successful `open` result.
    private var receivedChunks: [Data] = []
    private var receivedByteCount = 0
    private var receiveError: BluetoothClientError?
    private var channelWasClosed = false
    private var isStreaming = false
    private var streamOnData: ((Data) -> Void)?
    private var streamOnClosed: ((HuaweiSessionCloseReason) -> Void)?
    private var closeNotified = false
    private var pendingCloseReason: HuaweiSessionCloseReason?
    private var writeQueue: RFCOMMWriteQueue?
    /// Statistics of the most recently finished write; set before the write completion runs.
    ///
    /// Additive for `huabridge-bt-helper`: the helper reads it while handling the completion and
    /// attaches it to the successful `write` result only when the timing switch is on.
    public private(set) var lastWriteStatistics: RFCOMMWriteStatistics?
    /// How many RFCOMM fragments one write keeps in flight.
    ///
    /// `1` (the shipped default, and exactly the old behaviour) submits a fragment only after the
    /// previous completion. `2...4` overlap them so IOBluetooth can drain its own queue; ordering,
    /// the whole-write deadline and the poison-on-failure rules are unchanged. Resolved from
    /// `HUABRIDGE_HELPER_WRITE_WINDOW` when the session opens, so a live A/B needs no rebuild.
    public var writeWindow: Int

    public init(device: IOBluetoothDevice, timeout: TimeInterval) {
        self.device = device
        self.timeout = timeout
        self.writeWindow = RFCOMMWriteWindow.resolved(
            ProcessInfo.processInfo.environment[RFCOMMWriteWindow.environmentVariable]
        )
    }

    /// Additive API for `huabridge-bt-helper` (lane E): whether this session holds an open RFCOMM
    /// channel. Reads/writes stop being valid once this turns false.
    public var isOpen: Bool {
        !isClosed && !channelWasClosed && channel?.isOpen() == true
    }

    /// A receive-side failure that arrived while the channel was opening. The helper fails the
    /// `open` request instead of delivering a partial stream.
    public var pendingReceiveFailure: BluetoothClientError? {
        receiveError
    }

    /// Additive API for `huabridge-bt-helper` (lane E): the negotiated RFCOMM MTU of the open
    /// channel. `nil` before the channel opens; the helper reports it as the `open` result.
    public var currentMTU: UInt16? {
        channel?.getMTU()
    }

    public func discoverHuaweiRFCOMMChannel() throws -> BluetoothRFCOMMChannelID {
        try discoverRFCOMMChannel(serviceUUIDBytes: BluetoothClient.huaweiServiceUUIDBytes)
    }

    /// Additive API for `huabridge-bt-helper` (lane E): the same cached-SDP-first discovery as
    /// `discoverHuaweiRFCOMMChannel`, for a caller-supplied service UUID.
    public func discoverRFCOMMChannel(serviceUUIDBytes: [UInt8]) throws -> BluetoothRFCOMMChannelID {
        guard !sdpQueryStarted else {
            throw BluetoothClientError.operation("starting a second SDP query on one session", kIOReturnBusy)
        }
        sdpQueryStarted = true

        let uuid = IOBluetoothSDPUUID(data: Data(serviceUUIDBytes))
        // macOS keeps the SDP records it fetched while pairing/connecting. Reuse them when
        // present: a fresh SDP query from this process has been observed to never complete.
        if let cached = device.getServiceRecord(for: uuid) {
            var cachedChannel: BluetoothRFCOMMChannelID = 0
            if cached.getRFCOMMChannelID(&cachedChannel) == kIOReturnSuccess, cachedChannel != 0 {
                return cachedChannel
            }
        }
        let basebandConnectedBefore = device.isConnected()
        let delegate = BluetoothSDPQueryDelegate(lifecycle: sdpLifecycle)
        sdpDelegate = delegate
        // Query only the service we need. The no-UUID overload requests all SDP service
        // attributes, which is unnecessary here and can take much longer on some devices.
        let startStatus = device.performSDPQuery(delegate, uuids: [uuid])
        guard startStatus == kIOReturnSuccess else {
            throw BluetoothClientError.sdpQueryStartFailed(startStatus)
        }

        if !runUntil(timeout: timeout, condition: { self.sdpLifecycle.isTerminal }) {
            _ = sdpLifecycle.timeout()
        }

        switch sdpLifecycle.snapshot {
        case .pending, .timedOut:
            throw BluetoothClientError.sdpCallbackTimeout(
                timeout: timeout,
                basebandConnectedBefore: basebandConnectedBefore,
                basebandConnectedAfter: device.isConnected()
            )
        case .completed(let status):
            guard status == kIOReturnSuccess else {
                throw BluetoothClientError.sdpQueryFailed(status)
            }
        }

        guard let record = device.getServiceRecord(for: uuid) else {
            throw BluetoothClientError.serviceNotFound
        }
        var channelID: BluetoothRFCOMMChannelID = 0
        let lookupStatus = record.getRFCOMMChannelID(&channelID)
        guard lookupStatus == kIOReturnSuccess else {
            throw BluetoothClientError.operation("RFCOMM channel lookup", lookupStatus)
        }
        return channelID
    }

    public func connect() throws {
        try connect(resolvingChannel: { try self.discoverHuaweiRFCOMMChannel() })
    }

    /// Additive API for `huabridge-bt-helper` (lane E): open a known RFCOMM channel without SDP.
    public func connect(usingChannelID channelID: BluetoothRFCOMMChannelID) throws {
        try connect(resolvingChannel: { channelID })
    }

    private func connect(resolvingChannel channelID: () throws -> BluetoothRFCOMMChannelID) throws {
        guard !connectionStarted, !isClosed else {
            throw BluetoothClientError.operation("opening a Huawei session more than once", kIOReturnBusy)
        }
        connectionStarted = true
        do {
            let channelID = try channelID()
            var openedChannel: IOBluetoothRFCOMMChannel?
            let openStatus = device.openRFCOMMChannelAsync(&openedChannel, withChannelID: channelID, delegate: self)
            if let openedChannel { channel = openedChannel }
            guard openStatus == kIOReturnSuccess else {
                throw BluetoothClientError.operation("RFCOMM connection", openStatus)
            }

            guard runUntil(timeout: timeout, condition: { self.channelOpenCompleted }) else {
                throw BluetoothClientError.timeout("opening the RFCOMM channel")
            }
            guard channelOpenStatus == kIOReturnSuccess, self.channel != nil else {
                throw BluetoothClientError.operation("RFCOMM connection", channelOpenStatus)
            }
        } catch {
            close()
            throw error
        }
    }

    /// Starts event delivery after a successful open.
    ///
    /// Bytes that arrived while `connect` was waiting are buffered in `receivedChunks`, bounded at
    /// 256 chunks / 2 MiB. The helper emits its `open` result first and then calls this method, so
    /// those bytes are delivered in arrival order only after the successful result. A failed or
    /// abandoned open never reaches this method; its buffer is discarded by `close()`.
    public func startStreaming(
        onData: @escaping (Data) -> Void,
        onClosed: @escaping (HuaweiSessionCloseReason) -> Void
    ) {
        guard !isStreaming, !isClosed else { return }
        isStreaming = true
        streamOnData = onData
        streamOnClosed = onClosed

        let early = receivedChunks
        receivedChunks.removeAll(keepingCapacity: false)
        receivedByteCount = 0
        for chunk in early {
            onData(chunk)
        }

        if let receiveError {
            notifyClosed(.error(receiveError))
        } else if let pendingCloseReason {
            notifyClosed(pendingCloseReason)
        }
    }

    /// Splits one command at the current MTU and advances it from IOBluetooth write callbacks.
    ///
    /// The deadline covers the whole command. It is set once here and is not restarted for each
    /// fragment. The completion runs once, after the last fragment completed; a partial failure
    /// closes this session before the caller is told, so no later command starts on a stream whose
    /// frame prefix is already gone.
    public func write(
        _ bytes: Data,
        timeout: TimeInterval,
        completion: @escaping (Result<Void, BluetoothClientError>) -> Void
    ) {
        lastWriteStatistics = nil
        guard !isClosed, !channelWasClosed, let channel, channel.isOpen() else {
            completion(.failure(.channelClosed))
            return
        }
        let mtu = Int(channel.getMTU())
        guard mtu > 0 else {
            completion(.failure(.operation("RFCOMM reported a zero-byte MTU", kIOReturnError)))
            return
        }

        let queue: RFCOMMWriteQueue
        if let existing = writeQueue {
            queue = existing
        } else {
            queue = RFCOMMWriteQueue(
                mtu: mtu,
                window: writeWindow,
                submitFragment: { [weak self] fragment, done in
                    self?.submitFragment(fragment, completion: done) ?? kIOReturnNotOpen
                }
            )
            writeQueue = queue
        }

        queue.write(bytes, timeout: timeout) { [weak self] result in
            switch result {
            case .success:
                self?.lastWriteStatistics = queue.lastStatistics
                completion(.success(()))
            case .failure(let failure):
                let error = Self.clientError(for: failure.error)
                // `.closed` means `close()` or `rfcommChannelClosed` already aborted the queue.
                // Those paths own the close event (local, or `remote`); a partially sent frame is
                // the only case that needs a stream-failure close.
                let streamFailed = failure.error != .closed && !failure.streamUsable
                if streamFailed {
                    self?.abandonAfterWriteFailure()
                }
                completion(.failure(error))
                if streamFailed {
                    self?.notifyClosed(.writeFailure(error))
                }
            }
        }
    }

    public func close() {
        guard !isClosed else { return }
        isClosed = true
        let openChannel = channel
        channel = nil
        receivedChunks.removeAll(keepingCapacity: false)
        receivedByteCount = 0
        receiveError = nil
        streamOnData = nil
        streamOnClosed = nil
        writeQueue?.abort()
        writeQueue = nil
        if let openChannel, openChannel.isOpen() { _ = openChannel.close() }
    }

    @objc func rfcommChannelOpenComplete(_ channel: IOBluetoothRFCOMMChannel, status: IOReturn) {
        // The host can give up on an open (the helper's deadline, a timeout on the client side, or
        // a close) while IOBluetooth still completes it. A late completion must not install a
        // channel on a session nobody waits for: close it at once so this process never holds
        // RFCOMM for an abandoned open. On 2026-11-23 a stray helper did exactly that, and every
        // later open failed with `RFCOMM Channel connected: result: 0x38f`.
        guard !isClosed, !channelWasClosed else {
            if channel.isOpen() { _ = channel.close() }
            return
        }
        self.channel = channel
        channelOpenStatus = status
        channelOpenCompleted = true
    }

    @objc func rfcommChannelData(_ channel: IOBluetoothRFCOMMChannel, data: UnsafeMutableRawPointer, length: Int) {
        guard length > 0, !isClosed, !channelWasClosed else { return }
        // IOBluetooth borrows this buffer only for the duration of the callback.
        let chunk = Data(bytes: data, count: length)
        if isStreaming {
            streamOnData?(chunk)
            return
        }
        guard receiveError == nil else { return }
        guard receivedChunks.count < 256, receivedByteCount + chunk.count <= 2_097_152 else {
            receiveError = BluetoothClientError.tooManyUnmatchedMessages
            return
        }
        receivedChunks.append(chunk)
        receivedByteCount += chunk.count
    }

    @objc func rfcommChannelClosed(_ channel: IOBluetoothRFCOMMChannel) {
        guard !isClosed, !channelWasClosed else { return }
        channelWasClosed = true
        self.channel = nil
        // Let an in-flight write report its own failure before the close event.
        writeQueue?.abort()
        writeQueue = nil
        if isStreaming {
            notifyClosed(.remote)
        } else {
            // The open may still complete. Keep the early bytes and close reason for
            // `startStreaming`, which runs only after the successful open result.
            pendingCloseReason = .remote
        }
    }

    private func submitFragment(
        _ bytes: Data,
        completion: @escaping (IOReturn) -> Void
    ) -> IOReturn {
        guard !isClosed, !channelWasClosed, let channel, channel.isOpen() else {
            return kIOReturnNotOpen
        }
        let context = RFCOMMWriteContext(bytes: bytes, completion: completion)
        let refcon = Unmanaged.passRetained(context).toOpaque()
        let status = channel.writeAsync(context.buffer, length: UInt16(bytes.count), refcon: refcon)
        if status != kIOReturnSuccess {
            // IOBluetooth never took the buffer. Release it; the queue reports the queue failure.
            Unmanaged<RFCOMMWriteContext>.fromOpaque(refcon).release()
        }
        return status
    }

    /// A partial write failed. Keep the session closed and the stream unused from now on, but do
    /// not emit a close event here: the write result must precede `closed`/`error`.
    private func abandonAfterWriteFailure() {
        guard !isClosed else { return }
        isClosed = true
        let openChannel = channel
        channel = nil
        receivedChunks.removeAll(keepingCapacity: false)
        receivedByteCount = 0
        writeQueue?.abort()
        writeQueue = nil
        if let openChannel, openChannel.isOpen() { _ = openChannel.close() }
    }

    private func notifyClosed(_ reason: HuaweiSessionCloseReason) {
        guard !closeNotified else { return }
        closeNotified = true
        let handler = streamOnClosed
        streamOnData = nil
        streamOnClosed = nil
        handler?(reason)
    }

    private static func clientError(for reason: RFCOMMWriteFailure.Reason) -> BluetoothClientError {
        switch reason {
        case .timeout:
            return .timeout("sending a Huawei frame")
        case .closed:
            return .channelClosed
        case .busy:
            return .operation("sending a Huawei frame", kIOReturnBusy)
        case .channel(let status):
            return .operation("sending a Huawei frame", status)
        }
    }

    @objc func rfcommChannelWriteComplete(
        _ channel: IOBluetoothRFCOMMChannel,
        refcon: UnsafeMutableRawPointer?,
        status: IOReturn
    ) {
        guard let refcon else { return }
        let context = Unmanaged<RFCOMMWriteContext>.fromOpaque(refcon).takeRetainedValue()
        context.complete(status: status)
    }
}

/// Explicit Objective-C protocol conformance ensures IOBluetooth sees the callback selector
/// it documents (`sdpQueryComplete:status:`). Kept strongly by the session while waiting.
public final class BluetoothSDPQueryDelegate: NSObject, IOBluetoothDeviceAsyncCallbacks {
    private let lifecycle: BluetoothSDPQueryLifecycle

    public init(lifecycle: BluetoothSDPQueryLifecycle) {
        self.lifecycle = lifecycle
    }

    public func sdpQueryComplete(_ device: IOBluetoothDevice, status: IOReturn) {
        _ = lifecycle.complete(status: status)
    }

    public func remoteNameRequestComplete(_ device: IOBluetoothDevice, status: IOReturn) {}

    public func connectionComplete(_ device: IOBluetoothDevice, status: IOReturn) {}
}

/// Thread-safe, one-shot SDP callback state. A timeout wins atomically against any later
/// callback, so stale callbacks cannot change the result of an already-failed discovery.
public final class BluetoothSDPQueryLifecycle {
    public enum Snapshot: Equatable {
        case pending
        case completed(IOReturn)
        case timedOut
    }

    private let lock = NSLock()
    private var state: Snapshot = .pending

    public init() {}

    public var snapshot: Snapshot {
        lock.lock()
        defer { lock.unlock() }
        return state
    }

    public var isTerminal: Bool {
        switch snapshot {
        case .pending: return false
        case .completed, .timedOut: return true
        }
    }

    @discardableResult
    public func complete(status: IOReturn) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard case .pending = state else { return false }
        state = .completed(status)
        return true
    }

    @discardableResult
    public func timeout() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard case .pending = state else { return false }
        state = .timedOut
        return true
    }
}

/// Owns one fragment's buffer and completion for as long as IOBluetooth may still use them.
///
/// The refcon retains this object. A timeout or explicit close does not release it: a late
/// `rfcommChannelWriteComplete` still needs a valid buffer and must release the refcon itself.
/// If IOBluetooth never calls back, the object and its bounded fragment stay alive until the
/// helper process exits; freeing them from the timeout path would let IOBluetooth write into
/// released memory.
private final class RFCOMMWriteContext {
    private let lock = NSLock()
    private var completion: ((IOReturn) -> Void)?
    public let buffer: UnsafeMutableRawPointer

    public init(bytes: Data, completion: @escaping (IOReturn) -> Void) {
        self.completion = completion
        buffer = .allocate(byteCount: bytes.count, alignment: 1)
        bytes.copyBytes(to: buffer.assumingMemoryBound(to: UInt8.self), count: bytes.count)
    }

    public func complete(status: IOReturn) {
        lock.lock()
        let completion = self.completion
        self.completion = nil
        lock.unlock()
        completion?(status)
    }

    deinit {
        buffer.deallocate()
    }
}

private func runUntil(timeout: TimeInterval, condition: () -> Bool) -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while !condition(), Date() < deadline {
        let nextTick = min(deadline, Date().addingTimeInterval(0.05))
        _ = RunLoop.current.run(mode: .default, before: nextTick)
    }
    return condition()
}

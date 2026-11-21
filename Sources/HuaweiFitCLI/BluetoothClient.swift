import Foundation
import IOBluetooth
import CoreBluetooth

enum BluetoothClientError: Error, LocalizedError {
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

    var errorDescription: String? {
        switch self {
        case .bluetoothUnavailable:
            return "No powered-on Bluetooth controller is available. Check macOS Bluetooth settings."
        case .deviceNotFound(let address):
            return "No macOS Bluetooth device object is available for \(address). Pair/discoverability may be required; this tool does not pair devices."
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
        }
    }
}

struct BluetoothDeviceInfo {
    let name: String
    let address: String
    let paired: Bool

    var json: [String: Any] {
        ["name": name, "address": address, "paired": paired]
    }
}

struct BluetoothScanResult {
    let devices: [BluetoothDeviceInfo]
    let timedOut: Bool
}

enum BluetoothClient {
    static let huaweiServiceUUID = "82FF3820-8411-400C-B85A-55BDB32CF060"

    static func controllerStatus() -> (available: Bool, state: String) {
        guard let controller = IOBluetoothHostController.default() else {
            return (false, "unavailable")
        }
        let poweredOn = controller.powerState == kBluetoothHCIPowerStateON
        return (poweredOn, poweredOn ? "on" : "off")
    }

    static func pairedDevices() -> [IOBluetoothDevice] {
        (IOBluetoothDevice.pairedDevices() as? [IOBluetoothDevice]) ?? []
    }

    static func listPairedDevices() -> [BluetoothDeviceInfo] {
        pairedDevices().map(deviceInfo).sorted {
            $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending
        }
    }

    static func scan(timeout: TimeInterval) throws -> BluetoothScanResult {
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

    static func queryService(address: String, timeout: TimeInterval) throws -> (device: IOBluetoothDevice, channelID: BluetoothRFCOMMChannelID) {
        try requireBluetooth()
        let device = try resolveDevice(address)
        let client = HuaweiBluetoothSession(device: device, timeout: timeout)
        let channelID = try client.discoverHuaweiRFCOMMChannel()
        return (device, channelID)
    }

    static func openSession(address: String, timeout: TimeInterval) throws -> HuaweiBluetoothSession {
        try requireBluetooth()
        let device = try resolveDevice(address)
        let session = HuaweiBluetoothSession(device: device, timeout: timeout)
        try session.connect()
        return session
    }

    static func probe(address: String, timeout: TimeInterval, capturePath: String?) throws -> [String: Any] {
        try requireBluetooth()
        let device = try resolveDevice(address)
        let session = HuaweiBluetoothSession(device: device, timeout: timeout)
        do {
            let response = try session.probe()
            if let capturePath {
                try response.wireData.write(to: URL(fileURLWithPath: capturePath), options: .withoutOverwriting)
            }
            var result: [String: Any] = [
                "device": device.nameOrAddress ?? "Unknown device",
                "address": canonicalAddress(device),
                "serviceUUID": huaweiServiceUUID,
                "responseBytes": response.wireData.count,
                "crcValid": true,
                "parameters": try HuaweiLinkParameters.parse(response.payload),
                "authenticated": false,
                "healthDataSynced": false,
            ]
            if let capturePath { result["capturePath"] = capturePath }
            return result
        } catch {
            session.close()
            throw error
        }
    }

    /// One same-account pairing attempt following Gadgetbridge's BR path for the Watch Fit 4:
    /// LinkParams → DeviceStatus → SecurityNegotiation → (PIN) → HiChain auth/bind → encrypted
    /// capability discovery → account 0x1A/0x05. No time/settings/sync/reset command is sent.
    /// Never retries. `progress` receives redacted stage names only.
    static func pairSameAccount(
        address: String,
        timeout: TimeInterval,
        accountID: String,
        store: KeychainHuaweiCredentialStore,
        progress: (String) -> Void
    ) throws -> [String: Any] {
        try requireBluetooth()
        let device = try resolveDevice(address)
        let deviceAddress = canonicalAddress(device)
        let credentials = HuaweiCredentialLifecycle(store: store)
        let intent: HuaweiPairingIntent
        if try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) != nil {
            intent = .reconnect
        } else if try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) != nil {
            intent = .resumeBind
        } else {
            intent = .firstBind
        }
        let intentName: String = {
            switch intent {
            case .firstBind: return "firstBind"
            case .reconnect: return "reconnect"
            case .resumeBind: return "resumeBind"
            }
        }()

        let identity: HuaweiClientIdentity
        if let existing = try store.clientIdentity(deviceAddress: deviceAddress) {
            identity = existing
        } else {
            identity = try HuaweiClientIdentity.generate()
            try store.saveClientIdentity(identity, deviceAddress: deviceAddress)
        }

        var nextRequestID = UInt64(Date().timeIntervalSince1970 * 1000)
        let transport = HuaweiBluetoothSession(device: device, timeout: timeout)
        progress("opening RFCOMM")
        try transport.connect()
        defer { transport.close() }
        let wire = try transport.makeCommandSession()
        var state = HuaweiPairingStateMachine()
        // First bind waits for on-watch confirmation (Gadgetbridge allows 30 s for that step).
        let overallDeadline = ProcessInfo.processInfo.systemUptime + max(timeout, 20) + 60

        progress("authenticating (\(intentName))")
        let authenticated = try HuaweiAuthenticationCoordinator.authenticate(
            using: wire,
            state: &state,
            intent: intent,
            accountID: accountID,
            deviceAddress: deviceAddress,
            clientIdentity: identity,
            credentials: credentials,
            explicitConsent: true,
            deviceStatusRequired: true,
            legacyBondPolicy: .notRequired,
            phoneModel: "Mac",
            requestID: {
                defer { nextRequestID += 1 }
                return nextRequestID
            },
            overallDeadline: overallDeadline
        )
        progress("authenticated via \(authenticated.authenticationPath.rawValue)")

        let encrypted = try authenticated.makeEncryptedSession(wire: wire)
        progress("discovering capabilities")
        let capabilities = try HuaweiSameAccountPairingFlow.discoverCapabilities(
            using: encrypted, state: &state, overallDeadline: overallDeadline
        )
        progress("submitting configured account")
        let accountResponse: String
        do {
            let report = try HuaweiSameAccountPairingFlow.submitSameAccount(
                accountID: accountID,
                capabilities: capabilities,
                using: encrypted,
                state: &state,
                explicitConsent: true,
                overallDeadline: overallDeadline
            )
            accountResponse = report.assessment == .receivedButUnclassified ? "receivedButUnclassified" : "unknown"
        } catch HuaweiCommandSessionError.timeout {
            // Authentication already succeeded and the credential is stored; only the reply is missing.
            accountResponse = "sentNoReplyBeforeTimeout"
        }
        return [
            "device": device.nameOrAddress ?? "Unknown device",
            "intent": intentName,
            "authenticationPath": authenticated.authenticationPath.rawValue,
            "authenticated": true,
            "accountSubmitted": true,
            "accountResponse": accountResponse,
            "stages": state.history.map(\.rawValue),
            "settingsOrTimeWritten": false,
        ]
    }

    /// Radio-free diagnostics: reads only state macOS already holds for this process.
    static func diagnose(address: String) -> [String: Any] {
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

    static let huaweiServiceUUIDBytes: [UInt8] = [0x82, 0xff, 0x38, 0x20, 0x84, 0x11, 0x40, 0x0c, 0xb8, 0x5a, 0x55, 0xbd, 0xb3, 0x2c, 0xf0, 0x60]

    private static func bluetoothAuthorizationDescription() -> String {
        switch CBManager.authorization {
        case .allowedAlways: return "allowedAlways"
        case .denied: return "denied"
        case .restricted: return "restricted"
        case .notDetermined: return "notDetermined"
        @unknown default: return "unknown"
        }
    }

    static func deviceInfo(_ device: IOBluetoothDevice) -> BluetoothDeviceInfo {
        BluetoothDeviceInfo(
            name: device.nameOrAddress ?? "Unknown device",
            address: canonicalAddress(device),
            paired: device.isPaired()
        )
    }

    private static func requireBluetooth() throws {
        guard controllerStatus().available else { throw BluetoothClientError.bluetoothUnavailable }
    }

    private static func resolveDevice(_ suppliedAddress: String) throws -> IOBluetoothDevice {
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

    static func canonicalAddress(_ device: IOBluetoothDevice) -> String {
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

    init(timeout: TimeInterval) {
        self.timeout = timeout
    }

    func scan() throws -> (devices: [IOBluetoothDevice], timedOut: Bool) {
        guard let inquiry = IOBluetoothDeviceInquiry(delegate: self) else {
            throw BluetoothClientError.operation("Creating Bluetooth inquiry", kIOReturnError)
        }
        self.inquiry = inquiry
        inquiry.inquiryLength = UInt8(max(1, min(255, Int(ceil(timeout / 1.28)))))
        let startStatus = inquiry.start()
        guard startStatus == kIOReturnSuccess else {
            throw BluetoothClientError.operation("Bluetooth inquiry", startStatus)
        }

        let finished = runUntil(timeout: timeout + 5) { self.completed }
        if !finished {
            _ = inquiry.stop()
            _ = runUntil(timeout: 2) { self.completed }
        }
        guard completionError == kIOReturnSuccess || !completed || !finished else {
            throw BluetoothClientError.operation("Bluetooth inquiry", completionError)
        }
        return ((inquiry.foundDevices() as? [IOBluetoothDevice]) ?? [], !finished)
    }

    @objc func deviceInquiryComplete(_ sender: IOBluetoothDeviceInquiry, error: IOReturn, aborted: Bool) {
        completionError = error
        completed = true
    }

    @objc func deviceInquiryDeviceFound(_ sender: IOBluetoothDeviceInquiry, device: IOBluetoothDevice) {}
}

final class HuaweiBluetoothSession: NSObject, HuaweiByteTransport {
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
    private var receivedChunks: [Data] = []
    private var receivedByteCount = 0
    private var receiveError: Error?
    private var channelWasClosed = false
    private var negotiatedSliceSize: UInt16 = 244
    private var commandSession: HuaweiCommandSession?

    init(device: IOBluetoothDevice, timeout: TimeInterval) {
        self.device = device
        self.timeout = timeout
    }

    func discoverHuaweiRFCOMMChannel() throws -> BluetoothRFCOMMChannelID {
        guard !sdpQueryStarted else {
            throw BluetoothClientError.operation("starting a second SDP query on one session", kIOReturnBusy)
        }
        sdpQueryStarted = true

        let uuid = IOBluetoothSDPUUID(data: Data(BluetoothClient.huaweiServiceUUIDBytes))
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

    func probe() throws -> HuaweiMessage {
        try connect()
        defer { close() }
        return try request(serviceID: 0x01, commandID: 0x01, payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04]))
    }

    func connect() throws {
        guard !connectionStarted, !isClosed else {
            throw BluetoothClientError.operation("opening a Huawei session more than once", kIOReturnBusy)
        }
        connectionStarted = true
        do {
            let channelID = try discoverHuaweiRFCOMMChannel()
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

    /// The single command session used by the authentication coordinator over this RFCOMM channel.
    func makeCommandSession() throws -> HuaweiCommandSession {
        guard let channel, channel.isOpen(), !isClosed else { throw BluetoothClientError.channelClosed }
        guard commandSession == nil else {
            throw BluetoothClientError.operation("creating a second Huawei command session", kIOReturnBusy)
        }
        let session = HuaweiCommandSession(transport: self, timeout: timeout, sliceSize: Int(negotiatedSliceSize))
        commandSession = session
        return session
    }

    func setNegotiatedSliceSize(_ size: UInt16) throws {
        guard size > 0 else { throw HuaweiProtocolError.malformed("negotiated slice size must be positive") }
        negotiatedSliceSize = size
        try commandSession?.setSliceSize(size)
    }

    /// Sends one request and waits for the matching service/command response. The caller must
    /// keep only one request outstanding, matching Gadgetbridge's serialized Huawei request queue.
    func request(serviceID: UInt8, commandID: UInt8, payload: Data) throws -> HuaweiMessage {
        guard let channel, channel.isOpen() else { throw BluetoothClientError.channelClosed }
        if commandSession == nil {
            commandSession = HuaweiCommandSession(
                transport: self,
                timeout: timeout,
                sliceSize: Int(negotiatedSliceSize)
            )
        }
        return try commandSession!.request(serviceID: serviceID, commandID: commandID, payload: payload)
    }

    func write(_ bytes: Data) throws {
        try write(bytes, until: ProcessInfo.processInfo.systemUptime + timeout)
    }

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard let channel, channel.isOpen(), !isClosed else { throw BluetoothClientError.channelClosed }
        let mtu = Int(channel.getMTU())
        guard mtu > 0 else { throw HuaweiProtocolError.malformed("RFCOMM reported a zero-byte MTU") }

        var offset = 0
        while offset < bytes.count {
            guard ProcessInfo.processInfo.systemUptime < deadline else {
                throw BluetoothClientError.timeout("sending a Huawei frame")
            }
            let count = min(mtu, bytes.count - offset)
            let context = RFCOMMWriteContext(bytes: Data(bytes[offset..<(offset + count)]))
            let refcon = Unmanaged.passRetained(context).toOpaque()
            let status = channel.writeAsync(context.buffer, length: UInt16(count), refcon: refcon)
            guard status == kIOReturnSuccess else {
                _ = Unmanaged<RFCOMMWriteContext>.fromOpaque(refcon).takeRetainedValue()
                throw BluetoothClientError.operation("queueing a Huawei frame", status)
            }

            let completed = runUntil(timeout: max(0, deadline - ProcessInfo.processInfo.systemUptime)) {
                context.isCompleted || self.channelWasClosed || self.isClosed
            }
            guard completed, context.isCompleted else {
                throw ProcessInfo.processInfo.systemUptime >= deadline
                    ? BluetoothClientError.timeout("sending a Huawei frame")
                    : BluetoothClientError.channelClosed
            }
            guard let writeStatus = context.status, writeStatus == kIOReturnSuccess else {
                throw BluetoothClientError.operation("sending a Huawei frame", context.status ?? kIOReturnError)
            }
            offset += count
        }
    }

    func read(until deadline: TimeInterval) throws -> Data? {
        if !receivedChunks.isEmpty {
            let data = receivedChunks.removeFirst()
            receivedByteCount -= data.count
            return data
        }
        if let receiveError { throw receiveError }
        if channelWasClosed { throw BluetoothClientError.channelClosed }

        let remaining = deadline - ProcessInfo.processInfo.systemUptime
        guard remaining > 0 else { return nil }
        _ = runUntil(timeout: remaining) {
            !self.receivedChunks.isEmpty || self.receiveError != nil || self.channelWasClosed
        }
        if let receiveError { throw receiveError }
        if channelWasClosed && receivedChunks.isEmpty { throw BluetoothClientError.channelClosed }
        guard !receivedChunks.isEmpty else { return nil }
        let data = receivedChunks.removeFirst()
        receivedByteCount -= data.count
        return data
    }

    func close() {
        guard !isClosed else { return }
        isClosed = true
        commandSession?.close()
        let openChannel = channel
        channel = nil
        receivedChunks.removeAll(keepingCapacity: false)
        receivedByteCount = 0
        if let openChannel, openChannel.isOpen() { _ = openChannel.close() }
    }

    @objc func rfcommChannelOpenComplete(_ channel: IOBluetoothRFCOMMChannel, status: IOReturn) {
        self.channel = channel
        channelOpenStatus = status
        channelOpenCompleted = true
    }

    @objc func rfcommChannelData(_ channel: IOBluetoothRFCOMMChannel, data: UnsafeMutableRawPointer, length: Int) {
        guard length > 0, !isClosed else { return }
        let chunk = Data(bytes: data, count: length)
        guard receivedChunks.count < 256, receivedByteCount + chunk.count <= 2_097_152 else {
            receiveError = BluetoothClientError.tooManyUnmatchedMessages
            return
        }
        receivedChunks.append(chunk)
        receivedByteCount += chunk.count
    }

    @objc func rfcommChannelClosed(_ channel: IOBluetoothRFCOMMChannel) {
        channelWasClosed = true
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
final class BluetoothSDPQueryDelegate: NSObject, IOBluetoothDeviceAsyncCallbacks {
    private let lifecycle: BluetoothSDPQueryLifecycle

    init(lifecycle: BluetoothSDPQueryLifecycle) {
        self.lifecycle = lifecycle
    }

    @objc func sdpQueryComplete(_ device: IOBluetoothDevice, status: IOReturn) {
        _ = lifecycle.complete(status: status)
    }

    @objc func remoteNameRequestComplete(_ device: IOBluetoothDevice, status: IOReturn) {}

    @objc func connectionComplete(_ device: IOBluetoothDevice, status: IOReturn) {}
}

/// Thread-safe, one-shot SDP callback state. A timeout wins atomically against any later
/// callback, so stale callbacks cannot change the result of an already-failed discovery.
final class BluetoothSDPQueryLifecycle {
    enum Snapshot: Equatable {
        case pending
        case completed(IOReturn)
        case timedOut
    }

    private let lock = NSLock()
    private var state: Snapshot = .pending

    var snapshot: Snapshot {
        lock.lock()
        defer { lock.unlock() }
        return state
    }

    var isTerminal: Bool {
        switch snapshot {
        case .pending: return false
        case .completed, .timedOut: return true
        }
    }

    @discardableResult
    func complete(status: IOReturn) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard case .pending = state else { return false }
        state = .completed(status)
        return true
    }

    @discardableResult
    func timeout() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard case .pending = state else { return false }
        state = .timedOut
        return true
    }
}

private final class RFCOMMWriteContext {
    private let lock = NSLock()
    private var completionStatus: IOReturn?
    private var completionFinished = false
    let buffer: UnsafeMutableRawPointer

    var status: IOReturn? {
        lock.lock()
        defer { lock.unlock() }
        return completionStatus
    }

    var isCompleted: Bool {
        lock.lock()
        defer { lock.unlock() }
        return completionFinished
    }

    init(bytes: Data) {
        buffer = .allocate(byteCount: bytes.count, alignment: 1)
        bytes.copyBytes(to: buffer.assumingMemoryBound(to: UInt8.self), count: bytes.count)
    }

    func complete(status: IOReturn) {
        lock.lock()
        completionStatus = status
        completionFinished = true
        lock.unlock()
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

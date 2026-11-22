import Foundation

public protocol HuaweiClock {
    var now: TimeInterval { get }
}

public struct SystemHuaweiClock: HuaweiClock {
    public init() {}
    public var now: TimeInterval { ProcessInfo.processInfo.systemUptime }
}

public protocol HuaweiByteTransport: AnyObject {
    func write(_ bytes: Data, until deadline: TimeInterval) throws
    /// Returns the next received byte chunk, or nil when the deadline expires.
    func read(until deadline: TimeInterval) throws -> Data?
    func close()
}

public enum HuaweiCommandSessionError: Error, LocalizedError, Equatable {
    case timeout
    case closed
    case transportReleased
    case emptyRead
    case requestAlreadyInFlight
    case ambiguousResponseCorrelation(service: UInt8, command: UInt8)
    case invalidCorrelationMatcher
    case tooManyUnmatchedMessages
    case unexpectedMessage(service: UInt8, command: UInt8)
    case duplicateResponse

    public var errorDescription: String? {
        switch self {
        case .timeout: return "Timed out waiting for a Huawei response."
        case .closed: return "The Huawei transport is closed."
        case .transportReleased: return "The Huawei transport was released before the request completed."
        case .emptyRead: return "The Huawei transport returned an empty read before its deadline."
        case .requestAlreadyInFlight: return "Huawei requests must be serialized; another request is already in flight."
        case .ambiguousResponseCorrelation(let service, let command):
            return String(format: "Huawei request 0x%02x/0x%02x was already used on this connection; a late response could not be correlated safely.", service, command)
        case .invalidCorrelationMatcher: return "A correlation ID and response matcher must be supplied together."
        case .tooManyUnmatchedMessages: return "Too many unmatched Huawei messages; the session was stopped safely."
        case .unexpectedMessage(let service, let command):
            return String(format: "Received unexpected Huawei message 0x%02x/0x%02x; the session was stopped safely.", service, command)
        case .duplicateResponse: return "Received duplicate Huawei responses; the session was stopped safely."
        }
    }
}

/// One-request-at-a-time Huawei framing, response routing, and deadline handling.
/// It depends only on bytes, so tests can exercise this exact production session without Bluetooth.
public final class HuaweiCommandSession {
    // The transport is owned by its caller. A weak reference avoids a retain cycle when an
    // RFCOMM session owns this command session and also supplies the byte transport.
    private weak var transport: HuaweiByteTransport?
    private let clock: HuaweiClock
    private let timeout: TimeInterval
    private var decoder = HuaweiFrameDecoder()
    private let stateLock = NSLock()
    private var inFlight = false
    private var closed = false
    private var attemptedRequestKeys: Set<Data> = []
    private var decodedMessages: [HuaweiMessage] = []
    private(set) var sliceSize: Int

    /// Watch-initiated messages (`2C/05` file data, `2C/07` offers, `34/01` P2P) that are not the
    /// reply to the request in flight. The handler returns `true` when it consumed the message.
    /// Unconsumed messages still stop the session unless they are in `ignorableUnsolicited`.
    public var pushHandler: ((HuaweiMessage) throws -> Bool)?

    /// Data sync repeats the same service/command for each record (for example `07/0B` per index).
    /// The default stays false so pairing keeps its strict one-shot correlation guarantee.
    public var allowsRepeatedRequests = false

    /// Read-only sessions run for minutes and the watch pushes notifications (music state, weather,
    /// wear status) at any time. When true, unmatched messages are recorded and skipped instead of
    /// stopping the session. Pairing keeps the default (false) so protocol mistakes surface.
    public var ignoresUnhandledPushes = false
    public private(set) var ignoredPushes: [(service: UInt8, command: UInt8)] = []

    public init(transport: HuaweiByteTransport, clock: HuaweiClock = SystemHuaweiClock(), timeout: TimeInterval, sliceSize: Int = 244) {
        self.transport = transport
        self.clock = clock
        self.timeout = timeout
        self.sliceSize = sliceSize
    }

    public func setSliceSize(_ size: UInt16) throws {
        stateLock.lock()
        defer { stateLock.unlock() }
        guard !closed else { throw HuaweiCommandSessionError.closed }
        guard size > 0 else { throw HuaweiProtocolError.malformed("negotiated slice size must be positive") }
        sliceSize = Int(size)
    }

    public func request(
        serviceID: UInt8,
        commandID: UInt8,
        payload: Data,
        correlationID: Data? = nil,
        responseMatcher: ((HuaweiMessage) throws -> Bool)? = nil,
        overallDeadline: TimeInterval? = nil,
        ignoreUnsolicited: Bool = false
    ) throws -> HuaweiMessage {
        guard (correlationID == nil) == (responseMatcher == nil) else {
            throw HuaweiCommandSessionError.invalidCorrelationMatcher
        }
        stateLock.lock()
        guard !closed else {
            stateLock.unlock()
            throw HuaweiCommandSessionError.closed
        }
        guard !inFlight else {
            stateLock.unlock()
            throw HuaweiCommandSessionError.requestAlreadyInFlight
        }
        var requestKey = Data([serviceID, commandID])
        if let correlationID { requestKey.append(correlationID) }
        guard allowsRepeatedRequests || !attemptedRequestKeys.contains(requestKey) else {
            stateLock.unlock()
            close()
            throw HuaweiCommandSessionError.ambiguousResponseCorrelation(service: serviceID, command: commandID)
        }
        inFlight = true
        attemptedRequestKeys.insert(requestKey)
        let requestSliceSize = sliceSize
        stateLock.unlock()
        defer {
            stateLock.lock()
            inFlight = false
            stateLock.unlock()
        }

        do {
            guard let transport else { throw HuaweiCommandSessionError.transportReleased }
            let deadline = min(clock.now + timeout, overallDeadline ?? .infinity)
            guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
            HuaweiTrace.log("send", serviceID, commandID, payload)
            let frames = try HuaweiFrameEncoder.encode(
                serviceID: serviceID,
                commandID: commandID,
                payload: payload,
                sliceSize: requestSliceSize
            )
            for frame in frames {
                guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
                try transport.write(frame, until: deadline)
                guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
            }

            var response: HuaweiMessage?
            var discardedStaleResponses = 0
            while clock.now < deadline {
                let messages: [HuaweiMessage]
                if !decodedMessages.isEmpty {
                    messages = decodedMessages
                    decodedMessages.removeAll(keepingCapacity: true)
                } else {
                    guard let incoming = try transport.read(until: deadline) else {
                        throw HuaweiCommandSessionError.timeout
                    }
                    guard !incoming.isEmpty else { throw HuaweiCommandSessionError.emptyRead }
                    messages = try decoder.append(incoming)
                }
                guard messages.count <= 64 else {
                    throw HuaweiCommandSessionError.tooManyUnmatchedMessages
                }
                for message in messages {
                    HuaweiTrace.log("recv", message.serviceID, message.commandID, message.payload)
                    guard message.serviceID == serviceID && message.commandID == commandID else {
                        if let pushHandler, try pushHandler(message) { continue }
                        if ignoresUnhandledPushes {
                            ignoredPushes.append((message.serviceID, message.commandID))
                            continue
                        }
                        if ignoreUnsolicited || Self.ignorableUnsolicited.contains([message.serviceID, message.commandID]) {
                            discardedStaleResponses += 1
                            guard discardedStaleResponses <= 64 else {
                                throw HuaweiCommandSessionError.tooManyUnmatchedMessages
                            }
                            continue
                        }
                        throw HuaweiCommandSessionError.unexpectedMessage(
                            service: message.serviceID,
                            command: message.commandID
                        )
                    }
                    if let responseMatcher, try !responseMatcher(message) {
                        discardedStaleResponses += 1
                        guard discardedStaleResponses <= 64 else {
                            throw HuaweiCommandSessionError.tooManyUnmatchedMessages
                        }
                        continue
                    }
                    guard response == nil else { throw HuaweiCommandSessionError.duplicateResponse }
                    response = message
                }
                if let response { return response }
            }
            throw HuaweiCommandSessionError.timeout
        } catch {
            close()
            throw error
        }
    }

    /// Writes one command without waiting for a reply. Used by the file downloader, whose "reply"
    /// is a series of watch-initiated `2C/05` data pushes.
    public func send(serviceID: UInt8, commandID: UInt8, payload: Data) throws {
        stateLock.lock()
        guard !closed else { stateLock.unlock(); throw HuaweiCommandSessionError.closed }
        let inProgress = inFlight
        let requestSliceSize = sliceSize
        if !inProgress { inFlight = true }
        stateLock.unlock()
        defer {
            if !inProgress {
                stateLock.lock(); inFlight = false; stateLock.unlock()
            }
        }
        guard let transport else { throw HuaweiCommandSessionError.transportReleased }
        let deadline = clock.now + timeout
        HuaweiTrace.log("send", serviceID, commandID, payload)
        for frame in try HuaweiFrameEncoder.encode(
            serviceID: serviceID, commandID: commandID, payload: payload, sliceSize: requestSliceSize
        ) {
            try transport.write(frame, until: deadline)
        }
    }

    /// Returns the next decoded message, including watch-initiated pushes. Used to drain file
    /// data and P2P traffic after `send`. Does not close the session on timeout so the caller can
    /// treat silence as the end of a burst.
    public func readMessage(until deadline: TimeInterval) throws -> HuaweiMessage {
        stateLock.lock()
        guard !closed else { stateLock.unlock(); throw HuaweiCommandSessionError.closed }
        let inProgress = inFlight
        if !inProgress { inFlight = true }
        stateLock.unlock()
        defer {
            if !inProgress {
                stateLock.lock(); inFlight = false; stateLock.unlock()
            }
        }
        if !decodedMessages.isEmpty { return decodedMessages.removeFirst() }
        guard let transport else { throw HuaweiCommandSessionError.transportReleased }
        while clock.now < deadline {
            guard let incoming = try transport.read(until: deadline) else {
                throw HuaweiCommandSessionError.timeout
            }
            guard !incoming.isEmpty else { throw HuaweiCommandSessionError.emptyRead }
            let messages = try decoder.append(incoming)
            for message in messages {
                HuaweiTrace.log("recv", message.serviceID, message.commandID, message.payload)
            }
            decodedMessages.append(contentsOf: messages)
            if !decodedMessages.isEmpty { return decodedMessages.removeFirst() }
        }
        throw HuaweiCommandSessionError.timeout
    }

    /// Device-initiated notifications that Gadgetbridge routes to AsynchronousResponse and that
    /// carry no state this CLI acts on. Anything not listed still stops the session.
    /// 0x01/0x3D WearStatus: pushed by the Watch Fit 4 right after the HiChain bind completes.
    /// 0x37/0x04 DataSync DictDataCommand: pushed by the Watch Fit 4 right after 0x1A/0x05.
    public static let ignorableUnsolicited: Set<[UInt8]> = [[0x01, 0x3d], [0x37, 0x04]]

    public func close() {
        stateLock.lock()
        guard !closed else {
            stateLock.unlock()
            return
        }
        closed = true
        stateLock.unlock()
        transport?.close()
    }
}

import Foundation

public enum HuaweiDataChannelError: Error, LocalizedError, Equatable {
    case unexpectedMessage(service: UInt8, command: UInt8)
    case watchRejected(request: String, code: UInt32)
    case notAuthenticated

    public var errorDescription: String? {
        switch self {
        case .unexpectedMessage(let service, let command):
            return String(format: "Unexpected watch message 0x%02x/0x%02x.", service, command)
        case .watchRejected(let request, let code):
            return String(format: "The watch rejected %@ (0x%08x).", request, code)
        case .notAuthenticated: return "No verified credential is available; run `pair` first."
        }
    }
}

/// Encrypted request/response channel used for data reads. Unlike the pairing session it
/// tolerates repeated request keys, routes watch-initiated pushes to a handler (decrypting them
/// when they arrive as transaction envelopes) and lets the caller choose a per-request timeout.
public final class HuaweiDataChannel {
    public let wire: HuaweiCommandSession
    private var cipher: HuaweiEnvelopeCipher

    /// Called for messages that are not the reply to the request in flight. Return `true` to
    /// consume. The payload has already been decrypted when it was a transaction envelope.
    public var pushHandler: ((HuaweiMessage) throws -> Bool)?
    public var requestTimeout: TimeInterval

    public init(
        wire: HuaweiCommandSession,
        key: Data,
        encryptionMethod: UInt8,
        supportType: UInt8,
        initialCounter: UInt32 = 0,
        requestTimeout: TimeInterval = 10,
        random: @escaping (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) }
    ) throws {
        self.wire = wire
        self.cipher = try HuaweiEnvelopeCipher(
            key: key,
            encryptionMethod: encryptionMethod,
            supportType: supportType,
            initialCounter: initialCounter,
            random: random
        )
        self.requestTimeout = requestTimeout
        wire.allowsRepeatedRequests = true
        wire.pushHandler = { [weak self] message in
            guard let self, let handler = self.pushHandler else { return false }
            var delivered = message
            if HuaweiEnvelopeCipher.isEncryptedEnvelope(message.payload) {
                do {
                    delivered = HuaweiMessage(
                        serviceID: message.serviceID,
                        commandID: message.commandID,
                        payload: try self.cipher.open(message.payload),
                        wireData: message.wireData
                    )
                } catch {
                    return false
                }
            }
            return try handler(delivered)
        }
    }

    public var sliceSize: Int { wire.sliceSize }

    public func request(
        serviceID: UInt8,
        commandID: UInt8,
        payload: Data,
        encrypted: Bool = true,
        timeout: TimeInterval? = nil,
        overallDeadline: TimeInterval? = nil,
        responseMatcher: ((HuaweiMessage) throws -> Bool)? = nil,
        correlationID: Data? = nil
    ) throws -> HuaweiMessage {
        let envelope = encrypted ? try cipher.seal(payload) : payload
        let deadline = min(
            ProcessInfo.processInfo.systemUptime + (timeout ?? requestTimeout),
            overallDeadline ?? .infinity
        )
        let response = try wire.request(
            serviceID: serviceID,
            commandID: commandID,
            payload: envelope,
            correlationID: correlationID,
            responseMatcher: responseMatcher,
            overallDeadline: deadline,
            ignoreUnsolicited: true
        )
        // Gadgetbridge decrypts whenever the 0x7C marker is present, even for packets it sent as
        // plaintext (some watches encrypt 01/07 and 01/08 replies).
        guard HuaweiEnvelopeCipher.isEncryptedEnvelope(response.payload) else { return response }
        return HuaweiMessage(
            serviceID: response.serviceID,
            commandID: response.commandID,
            payload: try cipher.open(response.payload),
            wireData: response.wireData
        )
    }

    /// Sends without waiting for a reply (the watch answers with a burst of pushes).
    public func send(serviceID: UInt8, commandID: UInt8, payload: Data, encrypted: Bool = true) throws {
        try wire.send(serviceID: serviceID, commandID: commandID, payload: encrypted ? cipher.seal(payload) : payload)
    }

    /// Next watch message, including pushes. Throws `HuaweiCommandSessionError.timeout` when the
    /// burst ends. The payload is decrypted when it arrives as a transaction envelope.
    public func readMessage(timeout: TimeInterval) throws -> HuaweiMessage {
        let message = try wire.readMessage(until: ProcessInfo.processInfo.systemUptime + timeout)
        guard HuaweiEnvelopeCipher.isEncryptedEnvelope(message.payload) else { return message }
        guard let plaintext = try? cipher.open(message.payload) else { return message }
        return HuaweiMessage(
            serviceID: message.serviceID,
            commandID: message.commandID,
            payload: plaintext,
            wireData: message.wireData
        )
    }

    public func close() { wire.close() }
}

public enum HuaweiCapabilityProbe {
    /// Full discovery used by `fetch`: asks about every service Gadgetbridge knows, tolerates
    /// services the watch does not answer and reads the expanded-capability bitmap when offered.
    public static func discoverAll(
        using channel: HuaweiDataChannel,
        overallDeadline: TimeInterval? = nil
    ) throws -> (capabilities: HuaweiCapabilities, commandServicesRequested: [UInt8]) {
        let servicesResponse = try channel.request(
            serviceID: 0x01,
            commandID: HuaweiCapabilityDiscovery.supportedServicesCommand,
            payload: HuaweiCapabilityDiscovery.supportedServicesRequestPayload(),
            overallDeadline: overallDeadline
        )
        let services = try HuaweiCapabilityDiscovery.parseSupportedServices(servicesResponse.payload)

        let requested = ([0x01] + HuaweiCapabilityTable.knownServices).filter { services.contains($0) }
        let requestedCommands = requested.filter { HuaweiCapabilityTable.knownCommandsByService[$0] != nil }
        let commandsResponse = try channel.request(
            serviceID: 0x01,
            commandID: HuaweiCapabilityDiscovery.supportedCommandsCommand,
            payload: try HuaweiCapabilityDiscovery.supportedCommandsRequestPayload(for: requestedCommands),
            overallDeadline: overallDeadline
        )
        let commands = try HuaweiCapabilityDiscovery.parseSupportedCommands(
            commandsResponse.payload,
            requestedServices: requestedCommands,
            strict: false
        )

        var expanded: Set<UInt16> = []
        var supportsExpanded = false
        if commands[0x01]?.contains(HuaweiCapabilityDiscovery.expandCapabilitiesCommand) == true {
            supportsExpanded = true
            do {
                let expandedResponse = try channel.request(
                    serviceID: 0x01,
                    commandID: HuaweiCapabilityDiscovery.expandCapabilitiesCommand,
                    payload: HuaweiCapabilityDiscovery.expandCapabilitiesRequestPayload(),
                    overallDeadline: overallDeadline
                )
                expanded = try HuaweiCapabilityDiscovery.parseExpandedCapabilities(expandedResponse.payload)
            } catch {
                supportsExpanded = false
            }
        }

        return (
            HuaweiCapabilities(
                supportedServices: services,
                supportedCommandsByService: commands,
                expandedCapabilityIDs: expanded
            ),
            requestedCommands
        )
    }
}

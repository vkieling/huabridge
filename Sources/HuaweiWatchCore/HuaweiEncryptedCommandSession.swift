import Foundation

public enum HuaweiResponseProtection {
    case allowPlaintext
    case requireEncrypted
}

/// Adds the Huawei transaction TLV envelope above the byte-framing session. Handshake packets
/// remain explicitly clear; callers must opt into encrypted transactions command by command.
public final class HuaweiEncryptedCommandSession {
    private let wire: HuaweiCommandSession
    private var cipher: HuaweiEnvelopeCipher

    public init(
        wire: HuaweiCommandSession,
        key: Data,
        encryptionMethod: UInt8,
        supportType: UInt8,
        initialCounter: UInt32 = 0,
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
    }

    public func request(
        serviceID: UInt8,
        commandID: UInt8,
        payload: Data,
        encrypted: Bool,
        responseProtection: HuaweiResponseProtection = .allowPlaintext,
        correlationID: Data? = nil,
        responseMatcher: ((HuaweiMessage) throws -> Bool)? = nil,
        overallDeadline: TimeInterval? = nil,
        ignoreUnsolicited: Bool = false
    ) throws -> HuaweiMessage {
        do {
            let outboundPayload = encrypted ? try cipher.seal(payload) : payload
            let response = try wire.request(
                serviceID: serviceID,
                commandID: commandID,
                payload: outboundPayload,
                correlationID: correlationID,
                responseMatcher: responseMatcher,
                overallDeadline: overallDeadline,
                ignoreUnsolicited: ignoreUnsolicited
            )
            guard encrypted else { return response }

            let responseTLV = try HuaweiTLV.parse(response.payload)
            let encryptionFields = responseTLV.allValues(for: 0x7c)
            guard encryptionFields.count <= 1 else {
                throw HuaweiTransactionCryptoError.malformedEnvelope("encryption marker is duplicated")
            }
            guard !encryptionFields.isEmpty else {
                if case .requireEncrypted = responseProtection {
                    throw HuaweiTransactionCryptoError.malformedEnvelope("response was not encrypted")
                }
                return response
            }

            let plaintext = try cipher.open(response.payload)
            return HuaweiMessage(
                serviceID: response.serviceID,
                commandID: response.commandID,
                payload: plaintext,
                wireData: response.wireData
            )
        } catch {
            wire.close()
            throw error
        }
    }

    public func close() {
        wire.close()
    }
}

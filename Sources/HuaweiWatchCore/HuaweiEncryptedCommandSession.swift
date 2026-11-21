import Foundation

public enum HuaweiResponseProtection {
    case allowPlaintext
    case requireEncrypted
}

/// Adds the Huawei transaction TLV envelope above the byte-framing session. Handshake packets
/// remain explicitly clear; callers must opt into encrypted transactions command by command.
public final class HuaweiEncryptedCommandSession {
    private let wire: HuaweiCommandSession
    private let key: Data
    private let encryptionMethod: UInt8
    private let supportType: UInt8
    private let random: (Int) throws -> Data
    private var encryptionCounter: UInt32

    public init(
        wire: HuaweiCommandSession,
        key: Data,
        encryptionMethod: UInt8,
        supportType: UInt8,
        initialCounter: UInt32 = 0,
        random: @escaping (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) }
    ) throws {
        guard [16, 24, 32].contains(key.count) else { throw HuaweiTransactionCryptoError.invalidKeyLength }
        guard HuaweiEncryptionMethod(rawValue: encryptionMethod) != nil else {
            throw HuaweiTransactionCryptoError.unsupportedEncryptionMethod(encryptionMethod)
        }
        self.wire = wire
        self.key = key
        self.encryptionMethod = encryptionMethod
        self.supportType = supportType
        self.encryptionCounter = initialCounter
        self.random = random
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
            var outboundPayload = payload
            if encrypted {
                let next = try HuaweiTransactionCrypto.nextIV(
                    counter: encryptionCounter,
                    supportType: supportType,
                    random: random
                )
                encryptionCounter = next.nextCounter
                let method = supportType == 0x04 ? HuaweiEncryptionMethod.aesGCM.rawValue : encryptionMethod
                outboundPayload = try HuaweiTransactionCrypto.encryptEnvelope(
                    plaintext: payload,
                    key: key,
                    method: method,
                    iv: next.iv
                )
            }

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

            let method = supportType == 0x04 ? HuaweiEncryptionMethod.aesGCM.rawValue : encryptionMethod
            let plaintext = try HuaweiTransactionCrypto.decryptEnvelope(
                payload: response.payload,
                key: key,
                method: method
            )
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

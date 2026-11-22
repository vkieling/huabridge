import CryptoKit
import Foundation
import Security

public enum HuaweiAuthenticationError: Error, LocalizedError, Equatable {
    case invalidNonce
    case invalidSecretKey
    case missingSecretKey
    case malformedResponse(String)
    case rejectedResponse
    case unsupportedMode(UInt8)
    case unsupportedNegotiatedType(Int)
    case unsupportedAuthenticationVersion(UInt8)
    case unsupportedAuthenticationAlgorithm(UInt8)

    public var errorDescription: String? {
        switch self {
        case .invalidNonce: return "Huawei authentication requires 16-byte nonces."
        case .invalidSecretKey: return "The stored Huawei authentication credential has an invalid length."
        case .missingSecretKey: return "This Huawei authentication mode requires a stored credential."
        case .malformedResponse(let reason): return "Malformed Huawei authentication response: \(reason)"
        case .rejectedResponse: return "The watch's Huawei authentication proof did not match."
        case .unsupportedMode(let mode): return String(format: "Unsupported Huawei authentication support mode 0x%02x.", mode)
        case .unsupportedNegotiatedType(let type): return String(format: "Unsupported negotiated Huawei authentication type 0x%x.", type)
        case .unsupportedAuthenticationVersion(let version): return String(format: "Unsupported Huawei authentication version 0x%02x.", version)
        case .unsupportedAuthenticationAlgorithm(let algorithm): return String(format: "Unsupported Huawei authentication algorithm 0x%02x.", algorithm)
        }
    }
}

public enum HuaweiSecurityNegotiation {
    public static let serviceID: UInt8 = 0x01
    public static let commandID: UInt8 = 0x33

    public static func requestPayload(authMode: UInt8, deviceUUID: Data, phoneModel: String, encryptionMethod: UInt8?) -> Data {
        var fields: [(tag: UInt8, value: Data)] = [(0x01, Data([authMode]))]
        if authMode == 0x02 || authMode == 0x04 {
            fields.append((0x02, Data([0x01])))
        }
        fields.append((0x05, deviceUUID))
        fields.append((0x03, Data([0x01])))
        fields.append((0x04, Data([0x00])))
        if authMode == 0x04 {
            fields.append((0x06, Data()))
            fields.append((0x07, HuaweiTLV.encodeString(phoneModel)))
        }
        if encryptionMethod == 0x01 {
            fields.append((0x0d, Data([0x01])))
        }
        return HuaweiTLV.encode(fields)
    }

    public static func parseResponse(_ payload: Data) throws -> HuaweiSecurityNegotiationResult {
        let tlv = try HuaweiTLV.parse(payload)
        var authType = -1
        var xorValue: UInt8?

        if let first = try uniqueValue(0x01, in: tlv) {
            guard first.count == 1 else {
                throw HuaweiAuthenticationError.malformedResponse("tag 0x01 must be one byte")
            }
            if first[0] == 0x01 { authType = 0x0186a0 }
            if first[0] == 0x04 { xorValue = 0x04 }
        }
        if let second = try uniqueValue(0x02, in: tlv) {
            guard second.count == 1 else {
                throw HuaweiAuthenticationError.malformedResponse("tag 0x02 must be one byte")
            }
            authType = Int(second[0])
            if let xorValue { authType ^= Int(xorValue) }
        }
        if let override = try uniqueValue(0x7f, in: tlv) {
            guard override.count == 1 else {
                throw HuaweiAuthenticationError.malformedResponse("tag 0x7f must be one byte")
            }
            authType = Int(override[0])
        }

        return HuaweiSecurityNegotiationResult(
            negotiatedAuthType: authType,
            responseNonce: try uniqueValue(0x03, in: tlv)
        )
    }

    private static func uniqueValue(_ tag: UInt8, in tlv: HuaweiTLV) throws -> Data? {
        let values = tlv.allValues(for: tag)
        guard values.count <= 1 else {
            throw HuaweiAuthenticationError.malformedResponse(String(format: "tag 0x%02x is duplicated", tag))
        }
        return values.first
    }
}

public struct HuaweiSecurityNegotiationResult: Equatable {
    public let negotiatedAuthType: Int
    public let responseNonce: Data?
}

public enum HuaweiAuthenticationPath: String, Codable, Equatable {
    case legacy
    case hiChainLite
    case hiChain
}

public enum HuaweiAuthenticationPathSelector {
    /// Classifies Gadgetbridge's dispatch choice. The HiChain PAKE/STS exchange is not implemented
    /// in this CLI, so a future coordinator must reject `.hiChain` rather than downgrade it.
    public static func select(deviceSupportType: UInt8, negotiatedAuthType: Int?) throws -> HuaweiAuthenticationPath {
        switch deviceSupportType {
        case 0x00:
            return .legacy
        case 0x01, 0x02, 0x03, 0x04:
            guard let negotiatedAuthType, negotiatedAuthType >= 0 else {
                throw HuaweiAuthenticationError.unsupportedNegotiatedType(negotiatedAuthType ?? -1)
            }
            if negotiatedAuthType == 0x0186a0 || (negotiatedAuthType ^ 0x01) == 0x04 || (negotiatedAuthType ^ 0x02) == 0x04 {
                return .hiChain
            }
            if negotiatedAuthType == 0x01 || negotiatedAuthType == 0x02 {
                return .hiChainLite
            }
            throw HuaweiAuthenticationError.unsupportedNegotiatedType(negotiatedAuthType)
        default:
            throw HuaweiAuthenticationError.unsupportedMode(deviceSupportType)
        }
    }
}

public struct HuaweiAuthExchange {
    public let requestPayload: Data
    public let clientNonce: Data
    public let firstKey: Data

    private let expectedResponse: Data

    public init(requestPayload: Data, clientNonce: Data, firstKey: Data, expectedResponse: Data) {
        self.requestPayload = requestPayload
        self.clientNonce = clientNonce
        self.firstKey = firstKey
        self.expectedResponse = expectedResponse
    }

    public func verify(responsePayload: Data) throws {
        let tlv: HuaweiTLV
        do {
            tlv = try HuaweiTLV.parse(responsePayload)
        } catch {
            throw HuaweiAuthenticationError.malformedResponse(error.localizedDescription)
        }
        let proofs = tlv.allValues(for: 0x01)
        guard proofs.count == 1, let actual = proofs.first, actual.count == expectedResponse.count else {
            throw HuaweiAuthenticationError.malformedResponse("tag 0x01 must contain a 32-byte proof")
        }
        guard Self.constantTimeEqual(actual, expectedResponse) else {
            throw HuaweiAuthenticationError.rejectedResponse
        }
    }

    private static func constantTimeEqual(_ lhs: Data, _ rhs: Data) -> Bool {
        guard lhs.count == rhs.count else { return false }
        var difference: UInt8 = 0
        for (left, right) in zip(lhs, rhs) { difference |= left ^ right }
        return difference == 0
    }
}

public enum HuaweiLegacyAuthentication {
    public static let serviceID: UInt8 = 0x01
    public static let commandID: UInt8 = 0x13

    public static func makeExchange(
        parameters: HuaweiLinkParametersValue,
        authMode: UInt8,
        authAlgorithm: UInt8,
        secretKey: Data?,
        clientNonce: Data? = nil
    ) throws -> HuaweiAuthExchange {
        guard [0x01, 0x02, 0x03, 0x04].contains(parameters.authVersion) else {
            throw HuaweiAuthenticationError.unsupportedAuthenticationVersion(parameters.authVersion)
        }
        guard authMode == 0x00 || authMode == 0x02 else {
            throw HuaweiAuthenticationError.unsupportedMode(authMode)
        }
        if authMode == 0x02 && authAlgorithm != 0x00 && authAlgorithm != 0x01 {
            throw HuaweiAuthenticationError.unsupportedAuthenticationAlgorithm(authAlgorithm)
        }
        guard parameters.serverNonce.count == 16 else { throw HuaweiAuthenticationError.invalidNonce }
        let clientNonce = try clientNonce ?? randomNonce()
        guard clientNonce.count == 16 else { throw HuaweiAuthenticationError.invalidNonce }
        let doubleNonce = parameters.serverNonce + clientNonce
        let packetNonce = Data([0x00, parameters.authVersion]) + clientNonce

        let challenge: Data
        let expectedResponse: Data
        let firstKey: Data
        if authMode == 0x02 {
            guard let secretKey, !secretKey.isEmpty else { throw HuaweiAuthenticationError.missingSecretKey }
            if parameters.authVersion == 0x02 {
                guard secretKey.count == 16 else { throw HuaweiAuthenticationError.invalidSecretKey }
                let challengeMarker = Data([0x01, 0x00])
                let responseMarker = Data([0x01, 0x10])
                challenge = hmac(key: secretKey + challengeMarker, message: doubleNonce)
                expectedResponse = hmac(key: secretKey + responseMarker, message: doubleNonce)
                firstKey = secretKey
            } else {
                let challengeMaterial = try hiChainLiteDigest(
                    message: Data([0x01, 0x00]), key: secretKey, nonce: doubleNonce,
                    authVersion: parameters.authVersion, authAlgorithm: authAlgorithm
                )
                let responseMaterial = try hiChainLiteDigest(
                    message: Data([0x01, 0x10]), key: secretKey, nonce: doubleNonce,
                    authVersion: parameters.authVersion, authAlgorithm: authAlgorithm
                )
                challenge = Data(challengeMaterial.prefix(32))
                expectedResponse = Data(responseMaterial.prefix(32))
                firstKey = Data(challengeMaterial.dropFirst(32).prefix(16))
            }
        } else {
            let challengeMarker = parameters.authVersion == 0x04 ? Data([0x04, 0x00]) : Data([0x01, 0x00])
            let challengeMaterial = directDigest(message: challengeMarker, nonce: doubleNonce, authVersion: parameters.authVersion)
            let responseMaterial = directDigest(message: Data([0x01, 0x10]), nonce: doubleNonce, authVersion: parameters.authVersion)
            challenge = Data(challengeMaterial.prefix(32))
            expectedResponse = Data(responseMaterial.prefix(32))
            firstKey = Data(challengeMaterial.dropFirst(32).prefix(16))
        }

        var fields: [(tag: UInt8, value: Data)] = [(0x01, challenge), (0x02, packetNonce)]
        if authMode == 0x02 { fields.append((0x03, Data([authAlgorithm]))) }
        return HuaweiAuthExchange(
            requestPayload: HuaweiTLV.encode(fields),
            clientNonce: clientNonce,
            firstKey: firstKey,
            expectedResponse: expectedResponse
        )
    }

    private static func randomNonce() throws -> Data {
        try HuaweiSecureRandom.bytes(count: 16)
    }

    private static func directDigest(message: Data, nonce: Data, authVersion: UInt8) -> Data {
        let secret = digestSecret(for: authVersion)
        let step = hmac(key: secret + message, message: nonce)
        return hmac(key: step, message: nonce) + step
    }

    private static func hiChainLiteDigest(message: Data, key: Data, nonce: Data, authVersion: UInt8, authAlgorithm: UInt8) throws -> Data {
        let hashedKey = Data(SHA256.hash(data: Data(hex(key).utf8)))
        var secret = digestSecret(for: authVersion)
        for index in secret.indices { secret[index] ^= hashedKey[index] }
        let messageToDigest = secret + message
        let step: Data
        if authAlgorithm == 0x01 {
            step = pbkdf2SHA256(
                password: Data(hex(messageToDigest).utf8),
                salt: Data(hex(nonce).utf8),
                rounds: 1_000,
                outputLength: 32
            )
        } else {
            step = hmac(key: messageToDigest, message: nonce)
        }
        return hmac(key: step, message: nonce) + step
    }

    private static func digestSecret(for authVersion: UInt8) -> Data {
        switch authVersion {
        case 0x01, 0x04:
            return Data([0x70, 0xfb, 0x6c, 0x24, 0x03, 0x5f, 0xdb, 0x55, 0x2f, 0x38, 0x89, 0x8a, 0xee, 0xde, 0x3f, 0x69])
        case 0x02:
            return Data([0x93, 0xac, 0xde, 0xf7, 0x6a, 0xcb, 0x09, 0x85, 0x7d, 0xbf, 0xe5, 0x26, 0x1a, 0xab, 0xcd, 0x78])
        default:
            return Data([0x9c, 0x27, 0x63, 0xa9, 0xcc, 0xe1, 0x34, 0x76, 0x6d, 0xe3, 0xff, 0x61, 0x18, 0x20, 0x05, 0x53])
        }
    }

    private static func hmac(key: Data, message: Data) -> Data {
        let key = SymmetricKey(data: key)
        return Data(HMAC<SHA256>.authenticationCode(for: message, using: key))
    }

    private static func pbkdf2SHA256(password: Data, salt: Data, rounds: Int, outputLength: Int) -> Data {
        precondition(rounds > 0 && outputLength > 0)
        let blockCount = (outputLength + 31) / 32
        var output = Data()
        for block in 1...blockCount {
            var blockInput = salt
            blockInput.append(contentsOf: [UInt8((block >> 24) & 0xff), UInt8((block >> 16) & 0xff), UInt8((block >> 8) & 0xff), UInt8(block & 0xff)])
            var value = hmac(key: password, message: blockInput)
            var accumulated = value
            if rounds > 1 {
                for _ in 2...rounds {
                    value = hmac(key: password, message: value)
                    for index in accumulated.indices { accumulated[index] ^= value[index] }
                }
            }
            output.append(accumulated)
        }
        return Data(output.prefix(outputLength))
    }

    private static func hex(_ data: Data) -> String {
        data.map { String(format: "%02X", $0) }.joined()
    }
}

public struct HuaweiLegacyAuthenticationResult: Equatable {
    public let authenticationVersion: UInt8
    public let supportType: UInt8
    public let authenticationAlgorithm: UInt8
}

/// Executes only the unauthenticated LinkParams request and the legacy challenge exchange for
/// support type 0. It does not bind, send an account ID, query capabilities, or modify settings.
public enum HuaweiLegacyAuthenticationFlow {
    public static func authenticate(
        session: HuaweiCommandSession,
        clientNonce: Data? = nil
    ) throws -> HuaweiLegacyAuthenticationResult {
        do {
            let linkResponse = try session.request(
                serviceID: 0x01,
                commandID: 0x01,
                payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
            )
            let parameters = try HuaweiLinkParameters.parseTyped(linkResponse.payload)
            guard let supportType = parameters.deviceSupportType else {
                throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing device support type")
            }
            guard supportType == 0x00 else {
                throw HuaweiAuthenticationError.unsupportedMode(supportType)
            }
            guard let algorithm = parameters.authenticationAlgorithm else {
                throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing authentication algorithm")
            }
            guard let sliceSize = parameters.sliceSize, sliceSize > 0 else {
                throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing a positive slice size")
            }
            try session.setSliceSize(sliceSize)

            let exchange = try HuaweiLegacyAuthentication.makeExchange(
                parameters: parameters,
                authMode: 0x00,
                authAlgorithm: algorithm,
                secretKey: nil,
                clientNonce: clientNonce
            )
            let authResponse = try session.request(
                serviceID: HuaweiLegacyAuthentication.serviceID,
                commandID: HuaweiLegacyAuthentication.commandID,
                payload: exchange.requestPayload
            )
            try exchange.verify(responsePayload: authResponse.payload)
            return HuaweiLegacyAuthenticationResult(
                authenticationVersion: parameters.authVersion,
                supportType: supportType,
                authenticationAlgorithm: algorithm
            )
        } catch {
            session.close()
            throw error
        }
    }
}

public enum HuaweiSecureRandom {
    public static func bytes(count: Int) throws -> Data {
        guard count >= 0 else { throw HuaweiProtocolError.malformed("random byte count cannot be negative") }
        guard count > 0 else { return Data() }
        var bytes = [UInt8](repeating: 0, count: count)
        let status = bytes.withUnsafeMutableBytes { buffer in
            SecRandomCopyBytes(kSecRandomDefault, buffer.count, buffer.baseAddress!)
        }
        guard status == errSecSuccess else {
            throw HuaweiProtocolError.unsupported("secure random number generation failed")
        }
        return Data(bytes)
    }
}

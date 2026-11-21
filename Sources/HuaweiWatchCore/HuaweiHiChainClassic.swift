import CryptoKit
import Foundation

public enum HuaweiHiChainClassicError: Error, LocalizedError, Equatable {
    case invalidOperation(UInt8)
    case invalidIdentity
    case invalidPinCode
    case malformedResponse(String)
    case unexpectedResponseStep
    case peerProofRejected
    case unsupportedResponseType(UInt8)
    case invalidCredential

    public var errorDescription: String? {
        switch self {
        case .invalidOperation(let operation):
            return String(format: "Unsupported classic Huawei HiChain operation 0x%02x.", operation)
        case .invalidIdentity: return "The Huawei HiChain client identity is malformed."
        case .invalidPinCode: return "The Huawei HiChain first-bind PIN is missing."
        case .malformedResponse(let reason): return "Malformed classic Huawei HiChain response: \(reason)"
        case .unexpectedResponseStep: return "Huawei HiChain returned a response for a different protocol step."
        case .peerProofRejected: return "A Huawei HiChain peer proof did not match."
        case .unsupportedResponseType(let type):
            return String(format: "Unsupported classic Huawei HiChain response framing 0x%02x.", type)
        case .invalidCredential: return "Huawei HiChain returned an invalid authentication credential."
        }
    }
}

fileprivate enum HuaweiHiChainResponseStep: Equatable {
    case one
    case two
    case three
    case four
}

fileprivate struct HuaweiHiChainResponse {
    public let step: HuaweiHiChainResponseStep
    public let requestID: Data?
    /// Non-JSON (framing type != 0) result frame ending an operation, with its tag-0x02 op code.
    public var isResultFrame = false
    public var operationCode: UInt8?

    /// Gadgetbridge does not correlate by request ID at all. JSON steps keep our strict echo
    /// check; the final non-JSON result frame is matched by operation code instead, because the
    /// Watch Fit 4's op-2 result frame was not accepted under the request-ID check.
    public func correlates(requestID ours: Data, operationCode ourOperation: UInt8) -> Bool {
        if isResultFrame {
            if let operationCode { return operationCode == ourOperation }
            return true
        }
        guard let requestID else { return true }
        return requestID == ours
    }
    public let isoSalt: Data?
    public let peerAuthID: Data?
    public let peerToken: Data?
    public let returnCodeMAC: Data?
    public let nonce: Data?
    public let encryptedAuthToken: Data?
}

public struct HuaweiHiChainOutboundRequest {
    public let operationCode: UInt8
    public let messageID: UInt8
    public let requestID: UInt64
    public let payload: Data
    public let correlationID: Data
    fileprivate let expectedResponse: HuaweiHiChainResponseStep

    public func matches(_ message: HuaweiMessage) throws -> Bool {
        guard message.serviceID == HuaweiHiChainClassicExchange.serviceID,
              message.commandID == HuaweiHiChainClassicExchange.commandID else { return false }
        let response = try HuaweiHiChainClassicExchange.parseResponse(message.payload)
        guard response.step == expectedResponse else { return false }
        return response.correlates(requestID: Self.bigEndian(requestID), operationCode: operationCode)
    }

    private static func bigEndian(_ value: UInt64) -> Data {
        var value = value.bigEndian
        return withUnsafeBytes(of: &value) { Data($0) }
    }
}

public enum HuaweiHiChainClassicProgress {
    /// Send the next message in this operation. `issuedCredential` is persisted before that
    /// message is sent, so an interruption cannot lose newly issued trust material.
    case send(HuaweiHiChainOutboundRequest, issuedCredential: Data?)
    case authenticationCredential(Data)
    case sessionCredential(Data)
}

/// Stateful classic Huawei HiChain (device_auth) operation. Honor's separate PAKE/STS framing is
/// intentionally unsupported here. The caller runs each outbound request serially on the shared
/// byte session and feeds only its correlated response back into `receive`.
public final class HuaweiHiChainClassicExchange {
    public static let serviceID: UInt8 = 0x01
    public static let commandID: UInt8 = 0x28
    public static let groupID = "7B0BC0CBCE474F6C238D9661C63400B797B166EA7849B3A370FC73A9A236E989"

    private let operationCode: UInt8
    private let requestID: UInt64
    private let selfAuthID: Data
    private let baseKey: Data
    private let seed: Data
    private let randSelf: Data
    private let random: (Int) throws -> Data
    private var step: UInt8 = 1
    private var expectedResponse: HuaweiHiChainResponseStep = .one
    private var randPeer: Data?
    private var peerAuthID: Data?
    private var psk: Data?
    private var sessionKey: Data?
    private var challenge: Data?
    private var authToken: Data?
    private var started = false
    private var finished = false

    public static func initialBindBaseKey(pinCode: Data) throws -> Data {
        guard !pinCode.isEmpty else { throw HuaweiHiChainClassicError.invalidPinCode }
        let upperHex = pinCode.map { String(format: "%02X", $0) }.joined()
        return Data(SHA256.hash(data: Data(upperHex.utf8)))
    }

    public init(
        operationCode: UInt8,
        requestID: UInt64,
        selfAuthID: Data,
        baseKey: Data,
        random: @escaping (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) }
    ) throws {
        guard operationCode == 0x01 || operationCode == 0x02 else {
            throw HuaweiHiChainClassicError.invalidOperation(operationCode)
        }
        guard selfAuthID.count == 32,
              selfAuthID.allSatisfy({
                  (0x30...0x39).contains($0) || (0x41...0x46).contains($0)
              }) else {
            throw HuaweiHiChainClassicError.invalidIdentity
        }
        guard !baseKey.isEmpty else {
            throw operationCode == 0x01 ? HuaweiHiChainClassicError.invalidPinCode : HuaweiAuthenticationError.missingSecretKey
        }
        self.operationCode = operationCode
        self.requestID = requestID
        self.selfAuthID = selfAuthID
        self.baseKey = baseKey
        self.random = random
        self.seed = try random(32)
        self.randSelf = try random(16)
        guard seed.count == 32, randSelf.count == 16 else {
            throw HuaweiProtocolError.malformed("secure random source returned an invalid HiChain value")
        }
    }

    public func start() throws -> HuaweiHiChainOutboundRequest {
        guard !started, !finished else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
        started = true
        return try makeOutbound(messageID: 1, responseStep: .one)
    }

    public func receive(_ payload: Data) throws -> HuaweiHiChainClassicProgress {
        guard started, !finished else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
        let response = try Self.parseResponse(payload)
        guard response.correlates(requestID: Self.bigEndian(requestID), operationCode: operationCode) else {
            throw HuaweiHiChainClassicError.unexpectedResponseStep
        }
        guard response.step == expectedResponse else {
            throw HuaweiHiChainClassicError.unexpectedResponseStep
        }

        switch response.step {
        case .one:
            try receiveStepOne(response)
            step = 2
            return .send(try makeStepTwo(), issuedCredential: nil)
        case .two:
            try receiveStepTwo(response)
            deriveSessionKey()
            if operationCode == 0x01 {
                challenge = try random(16)
                guard challenge?.count == 16 else {
                    throw HuaweiProtocolError.malformed("secure random source returned an invalid HiChain challenge")
                }
                step = 3
                return .send(try makeStepThree(), issuedCredential: nil)
            }
            // Gadgetbridge skips request message 0x13 on reconnect and sends the result message
            // using messageID 3 while the internal protocol step advances to 4.
            step = 4
            return .send(try makeStepFour(messageID: 3), issuedCredential: nil)
        case .three:
            guard operationCode == 0x01 else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
            authToken = try receiveStepThree(response)
            step = 4
            return .send(try makeStepFour(messageID: 4), issuedCredential: authToken)
        case .four:
            guard operationCode == 0x01 || operationCode == 0x02 else {
                throw HuaweiHiChainClassicError.unexpectedResponseStep
            }
            finished = true
            guard let sessionKey else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
            if operationCode == 0x01 {
                guard let authToken else { throw HuaweiHiChainClassicError.invalidCredential }
                return .authenticationCredential(authToken)
            }
            return .sessionCredential(try deriveReturnedCredential(sessionKey: sessionKey))
        }
    }

    fileprivate static func parseResponse(_ payload: Data) throws -> HuaweiHiChainResponse {
        let tlv: HuaweiTLV
        do {
            tlv = try HuaweiTLV.parse(payload)
        } catch {
            throw HuaweiHiChainClassicError.malformedResponse(error.localizedDescription)
        }
        guard let type = try uniqueValue(0x04, in: tlv), type.count == 1 else {
            throw HuaweiHiChainClassicError.malformedResponse("missing or invalid framing type")
        }
        let requestID = try uniqueValue(0x03, in: tlv)
        if let requestID, requestID.count != 8 {
            throw HuaweiHiChainClassicError.malformedResponse("request ID must be eight bytes")
        }

        guard type[0] == 0x00 else {
            var result = HuaweiHiChainResponse(
                step: .four,
                requestID: requestID,
                isoSalt: nil,
                peerAuthID: nil,
                peerToken: nil,
                returnCodeMAC: nil,
                nonce: nil,
                encryptedAuthToken: nil
            )
            result.isResultFrame = true
            if let op = try uniqueValue(0x02, in: tlv), op.count == 1 { result.operationCode = op[0] }
            return result
        }
        // The Watch Fit 4 NUL-terminates the JSON string (observed). Android's org.json, used by
        // Gadgetbridge, ignores trailing bytes; Foundation's JSONSerialization does not.
        guard var jsonData = try uniqueValue(0x01, in: tlv) else {
            throw HuaweiHiChainClassicError.malformedResponse("missing JSON payload")
        }
        while jsonData.last == 0x00 { jsonData.removeLast() }
        guard let jsonString = String(data: jsonData, encoding: .utf8),
              let objectData = jsonString.data(using: .utf8),
              let envelope = try JSONSerialization.jsonObject(with: objectData) as? [String: Any],
              let body = envelope["payload"] as? [String: Any] else {
            throw HuaweiHiChainClassicError.malformedResponse("missing JSON payload")
        }
        if let errorCode = body["errorCode"] as? Int, errorCode != 0 {
            throw HuaweiHiChainClassicError.malformedResponse("peer returned a nonzero error code")
        }

        if body.keys.contains("isoSalt") {
            guard let salt = try hexField("isoSalt", in: body),
                  let authID = try hexField("peerAuthId", in: body),
                  let token = try hexField("token", in: body),
                  let userType = body["peerUserType"] as? Int,
                  salt.count == 16, !authID.isEmpty, token.count == 32, userType >= 0 else {
                throw HuaweiHiChainClassicError.malformedResponse("invalid step-one fields")
            }
            return HuaweiHiChainResponse(step: .one, requestID: requestID, isoSalt: salt, peerAuthID: authID,
                                         peerToken: token, returnCodeMAC: nil, nonce: nil, encryptedAuthToken: nil)
        }
        if body.keys.contains("returnCodeMac") {
            guard let mac = try hexField("returnCodeMac", in: body), mac.count == 32 else {
                throw HuaweiHiChainClassicError.malformedResponse("invalid step-two proof")
            }
            return HuaweiHiChainResponse(step: .two, requestID: requestID, isoSalt: nil, peerAuthID: nil,
                                         peerToken: nil, returnCodeMAC: mac, nonce: nil, encryptedAuthToken: nil)
        }
        if body.keys.contains("encAuthToken") {
            guard let nonce = try hexField("nonce", in: body), nonce.count == 12,
                  let token = try hexField("encAuthToken", in: body), token.count >= 16 else {
                throw HuaweiHiChainClassicError.malformedResponse("invalid step-three fields")
            }
            return HuaweiHiChainResponse(step: .three, requestID: requestID, isoSalt: nil, peerAuthID: nil,
                                         peerToken: nil, returnCodeMAC: nil, nonce: nonce, encryptedAuthToken: token)
        }
        throw HuaweiHiChainClassicError.malformedResponse("unrecognized JSON step")
    }

    private func receiveStepOne(_ response: HuaweiHiChainResponse) throws {
        guard let randPeer = response.isoSalt,
              let peerAuthID = response.peerAuthID,
              let peerToken = response.peerToken else {
            throw HuaweiHiChainClassicError.malformedResponse("incomplete step-one data")
        }
        let psk = hmac(key: baseKey, message: seed)
        let expected = hmac(key: psk, message: randPeer + randSelf + selfAuthID + peerAuthID)
        guard constantTimeEqual(peerToken, expected) else { throw HuaweiHiChainClassicError.peerProofRejected }
        self.randPeer = randPeer
        self.peerAuthID = peerAuthID
        self.psk = psk
    }

    private func receiveStepTwo(_ response: HuaweiHiChainResponse) throws {
        guard let randPeer, let peerAuthID, let psk,
              let received = response.returnCodeMAC else {
            throw HuaweiHiChainClassicError.malformedResponse("incomplete step-two data")
        }
        let expected = hmac(key: psk, message: Data([0x00, 0x00, 0x00, 0x00]))
        guard constantTimeEqual(received, expected) else { throw HuaweiHiChainClassicError.peerProofRejected }
        _ = (randPeer, peerAuthID)
    }

    private func receiveStepThree(_ response: HuaweiHiChainResponse) throws -> Data {
        guard let sessionKey, let challenge,
              let nonce = response.nonce,
              let encryptedAuthToken = response.encryptedAuthToken else {
            throw HuaweiHiChainClassicError.malformedResponse("incomplete step-three data")
        }
        let token = try openGCM(encryptedAuthToken, key: sessionKey, nonce: nonce, authenticating: challenge)
        guard [16, 24, 32].contains(token.count) else { throw HuaweiHiChainClassicError.invalidCredential }
        return token
    }

    private func deriveSessionKey() {
        guard let psk, let randPeer else { return }
        let key = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: psk),
            salt: randSelf + randPeer,
            info: Data("hichain_iso_session_key".utf8),
            outputByteCount: 32
        )
        sessionKey = key.withUnsafeBytes { Data($0) }
    }

    private func deriveReturnedCredential(sessionKey: Data) throws -> Data {
        guard let randPeer else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
        let key = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: sessionKey),
            salt: randSelf + randPeer,
            info: Data("hichain_return_key".utf8),
            outputByteCount: 32
        )
        return key.withUnsafeBytes { Data($0) }
    }

    private func makeStepTwo() throws -> HuaweiHiChainOutboundRequest {
        guard let randPeer, let peerAuthID, let psk else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
        let message = randSelf + randPeer + peerAuthID + selfAuthID
        let token = hmac(key: psk, message: message)
        let payload: [String: Any] = [
            "peerAuthId": hex(selfAuthID),
            "token": hex(token),
        ]
        return try makeOutbound(messageID: 2, responseStep: .two, payload: payload, deviceLevel: operationCode == 0x02)
    }

    private func makeStepThree() throws -> HuaweiHiChainOutboundRequest {
        guard let sessionKey, let challenge else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
        let nonce = try random(12)
        guard nonce.count == 12 else { throw HuaweiProtocolError.malformed("secure random source returned an invalid HiChain nonce") }
        let encrypted = try sealGCM(challenge, key: sessionKey, nonce: nonce, authenticating: Data("hichain_iso_exchange".utf8))
        return try makeOutbound(messageID: 3, responseStep: .three, payload: [
            "nonce": hex(nonce),
            "encData": hex(encrypted),
        ])
    }

    private func makeStepFour(messageID: UInt8) throws -> HuaweiHiChainOutboundRequest {
        guard let sessionKey else { throw HuaweiHiChainClassicError.unexpectedResponseStep }
        let nonce = try random(12)
        guard nonce.count == 12 else { throw HuaweiProtocolError.malformed("secure random source returned an invalid HiChain nonce") }
        let encrypted = try sealGCM(
            Data([0x00, 0x00, 0x00, 0x00]),
            key: sessionKey,
            nonce: nonce,
            authenticating: Data("hichain_iso_result".utf8)
        )
        return try makeOutbound(messageID: messageID, responseStep: .four, payload: [
            "nonce": hex(nonce),
            "encResult": hex(encrypted),
            "operationCode": Int(operationCode),
        ])
    }

    private func makeOutbound(
        messageID: UInt8,
        responseStep: HuaweiHiChainResponseStep,
        payload extra: [String: Any] = [:],
        deviceLevel: Bool = false
    ) throws -> HuaweiHiChainOutboundRequest {
        var jsonPayload: [String: Any] = [
            "version": ["minVersion": "1.0.0", "currentVersion": "2.0.16"],
        ]
        for (key, value) in extra { jsonPayload[key] = value }

        if messageID == 1, operationCode == 0x01 {
            jsonPayload["isoSalt"] = hex(randSelf)
            jsonPayload["peerAuthId"] = hex(selfAuthID)
            jsonPayload["operationCode"] = Int(operationCode)
            jsonPayload["seed"] = hex(seed)
            jsonPayload["peerUserType"] = 0
        } else if messageID == 1, operationCode == 0x02 {
            jsonPayload["isoSalt"] = hex(randSelf)
            jsonPayload["peerAuthId"] = hex(selfAuthID)
            jsonPayload["operationCode"] = Int(operationCode)
            jsonPayload["seed"] = hex(seed)
            jsonPayload["peerUserType"] = 0
            jsonPayload["pkgName"] = "com.huawei.devicegroupmanage"
            jsonPayload["serviceType"] = Self.groupID
            jsonPayload["keyLength"] = 0x20
        }

        var message = Int(messageID)
        if operationCode == 0x02 { message |= 0x10 }
        var value: [String: Any] = [
            "authForm": 0,
            "payload": jsonPayload,
            "groupAndModuleVersion": "2.0.1",
            "message": message,
        ]
        if operationCode == 0x01 {
            value["requestId"] = String(requestID)
            value["groupId"] = Self.groupID
            value["groupName"] = "health_group_name"
            value["groupOp"] = 2
            value["groupType"] = 256
            value["peerDeviceId"] = String(decoding: selfAuthID, as: UTF8.self)
            value["connDeviceId"] = String(decoding: selfAuthID, as: UTF8.self)
            value["appId"] = "com.huawei.health"
            value["ownerName"] = ""
        } else if deviceLevel || messageID == 1 {
            value["isDeviceLevel"] = false
        }

        let jsonData: Data
        do {
            jsonData = try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
        } catch {
            throw HuaweiHiChainClassicError.malformedResponse("could not encode request JSON")
        }
        let requestIDBytes = Self.bigEndian(requestID)
        let tlv = HuaweiTLV.encode([
            (0x01, jsonData),
            (0x02, Data([operationCode])),
            (0x03, requestIDBytes),
        ])
        expectedResponse = responseStep
        var correlation = Data([operationCode])
        correlation.append(requestIDBytes)
        correlation.append(messageID)
        return HuaweiHiChainOutboundRequest(
            operationCode: operationCode,
            messageID: messageID,
            requestID: requestID,
            payload: tlv,
            correlationID: correlation,
            expectedResponse: responseStep
        )
    }

    private func hmac(key: Data, message: Data) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: message, using: SymmetricKey(data: key)))
    }

    private func sealGCM(_ plaintext: Data, key: Data, nonce: Data, authenticating aad: Data) throws -> Data {
        do {
            let box = try AES.GCM.seal(plaintext, using: SymmetricKey(data: key), nonce: AES.GCM.Nonce(data: nonce), authenticating: aad)
            return box.ciphertext + box.tag
        } catch {
            throw HuaweiHiChainClassicError.malformedResponse("AES-GCM encryption failed")
        }
    }

    private func openGCM(_ sealed: Data, key: Data, nonce: Data, authenticating aad: Data) throws -> Data {
        guard sealed.count >= 16 else { throw HuaweiHiChainClassicError.malformedResponse("AES-GCM token is too short") }
        let box: AES.GCM.SealedBox
        do {
            box = try AES.GCM.SealedBox(
                nonce: AES.GCM.Nonce(data: nonce),
                ciphertext: Data(sealed.dropLast(16)),
                tag: Data(sealed.suffix(16))
            )
            return try AES.GCM.open(box, using: SymmetricKey(data: key), authenticating: aad)
        } catch {
            throw HuaweiHiChainClassicError.peerProofRejected
        }
    }

    private static func hexField(_ key: String, in object: [String: Any]) throws -> Data? {
        guard let value = object[key] as? String else {
            throw HuaweiHiChainClassicError.malformedResponse("missing \(key)")
        }
        return try decodeHex(value)
    }

    private static func decodeHex(_ value: String) throws -> Data {
        let bytes = Array(value.utf8)
        guard bytes.count % 2 == 0 else { throw HuaweiHiChainClassicError.malformedResponse("odd-length hexadecimal field") }
        var data = Data()
        data.reserveCapacity(bytes.count / 2)
        var index = 0
        while index < bytes.count {
            guard let high = hexNibble(bytes[index]), let low = hexNibble(bytes[index + 1]) else {
                throw HuaweiHiChainClassicError.malformedResponse("non-hexadecimal field")
            }
            data.append((high << 4) | low)
            index += 2
        }
        return data
    }

    private static func hexNibble(_ byte: UInt8) -> UInt8? {
        switch byte {
        case 0x30...0x39: return byte - 0x30
        case 0x41...0x46: return byte - 0x41 + 10
        case 0x61...0x66: return byte - 0x61 + 10
        default: return nil
        }
    }

    private func hex(_ data: Data) -> String {
        data.map { String(format: "%02X", $0) }.joined()
    }

    private func constantTimeEqual(_ lhs: Data, _ rhs: Data) -> Bool {
        guard lhs.count == rhs.count else { return false }
        var difference: UInt8 = 0
        for (left, right) in zip(lhs, rhs) { difference |= left ^ right }
        return difference == 0
    }

    private static func uniqueValue(_ tag: UInt8, in tlv: HuaweiTLV) throws -> Data? {
        let values = tlv.allValues(for: tag)
        guard values.count <= 1 else {
            throw HuaweiHiChainClassicError.malformedResponse(String(format: "tag 0x%02x is duplicated", tag))
        }
        return values.first
    }

    private static func bigEndian(_ value: UInt64) -> Data {
        var value = value.bigEndian
        return withUnsafeBytes(of: &value) { Data($0) }
    }
}

public enum HuaweiHiChainClassicFlow {
    public static func runOperation(
        _ exchange: HuaweiHiChainClassicExchange,
        using session: HuaweiCommandSession,
        overallDeadline: TimeInterval? = nil,
        onCredentialIssued: ((Data) throws -> Void)? = nil
    ) throws -> Data {
        do {
            var outbound = try exchange.start()
            while true {
                let response = try session.request(
                    serviceID: HuaweiHiChainClassicExchange.serviceID,
                    commandID: HuaweiHiChainClassicExchange.commandID,
                    payload: outbound.payload,
                    correlationID: outbound.correlationID,
                    responseMatcher: { try outbound.matches($0) },
                    overallDeadline: overallDeadline
                )
                switch try exchange.receive(response.payload) {
                case .send(let next, let issuedCredential):
                    if let issuedCredential { try onCredentialIssued?(issuedCredential) }
                    outbound = next
                case .authenticationCredential(let credential), .sessionCredential(let credential):
                    return credential
                }
            }
        } catch {
            session.close()
            throw error
        }
    }

    public static func bindOrReconnect(
        intent: HuaweiPairingIntent,
        pinCode: Data?,
        accountID: String,
        deviceAddress: String,
        clientIdentity: HuaweiClientIdentity,
        credentials: HuaweiCredentialLifecycle,
        authenticationMode: HuaweiStoredAuthenticationMode,
        using session: HuaweiCommandSession,
        explicitConsent: Bool,
        requestID: () throws -> UInt64,
        random: @escaping (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) },
        overallDeadline: TimeInterval? = nil
    ) throws -> Data {
        guard explicitConsent else { throw HuaweiPairingCoordinatorError.explicitConsentRequired }
        try clientIdentity.validate()

        switch intent {
        case .firstBind:
            guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
            }
            guard try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                throw HuaweiCredentialLifecycleError.pendingCredentialExists
            }
            guard let pinCode, !pinCode.isEmpty else { throw HuaweiHiChainClassicError.invalidPinCode }
            let pinKey = try HuaweiHiChainClassicExchange.initialBindBaseKey(pinCode: pinCode)
            let authExchange = try HuaweiHiChainClassicExchange(
                operationCode: 0x01,
                requestID: requestID(),
                selfAuthID: clientIdentity.securityNegotiationUUID,
                baseKey: pinKey,
                random: random
            )
            var pendingWasSaved = false
            let authToken = try runOperation(authExchange, using: session, overallDeadline: overallDeadline) { token in
                try credentials.beginRegistration(
                    credential: token,
                    accountID: accountID,
                    deviceAddress: deviceAddress,
                    authenticationMode: authenticationMode
                )
                pendingWasSaved = true
            }
            guard pendingWasSaved else { throw HuaweiCredentialLifecycleError.invalidCredentialRecord }

            let bindExchange = try HuaweiHiChainClassicExchange(
                operationCode: 0x02,
                requestID: requestID(),
                selfAuthID: clientIdentity.securityNegotiationUUID,
                baseKey: authToken,
                random: random
            )
            // Gadgetbridge persists the op-1 authToken ("authkey") as the long-term secret used
            // as the PSK base for later op-2 reconnects; the op-2 "hichain_return_key" output is
            // only this session's transaction key (paramsProvider.setSecretKey, in memory).
            let sessionKey = try runOperation(bindExchange, using: session, overallDeadline: overallDeadline)
            _ = try credentials.promotePending(
                accountID: accountID,
                deviceAddress: deviceAddress,
                evidence: .classicHiChainBindProofsVerified
            )
            return sessionKey

        case .resumeBind:
            guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
            }
            guard let authToken = try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) else {
                throw HuaweiCredentialLifecycleError.noPendingCredential
            }
            guard try credentials.pendingAuthenticationMode(accountID: accountID, deviceAddress: deviceAddress) == authenticationMode else {
                throw HuaweiCredentialLifecycleError.credentialModeMismatch
            }
            let bindExchange = try HuaweiHiChainClassicExchange(
                operationCode: 0x02,
                requestID: requestID(),
                selfAuthID: clientIdentity.securityNegotiationUUID,
                baseKey: authToken,
                random: random
            )
            // Peer proofs (step-1 token, step-2 returnCodeMac) are verified inside the exchange;
            // a mismatch throws before promotion, leaving the pending token untouched.
            let sessionKey = try runOperation(bindExchange, using: session, overallDeadline: overallDeadline)
            _ = try credentials.promotePending(
                accountID: accountID,
                deviceAddress: deviceAddress,
                evidence: .classicHiChainBindProofsVerified
            )
            return sessionKey

        case .reconnect:
            guard try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                throw HuaweiCredentialLifecycleError.pendingCredentialExists
            }
            guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) != nil else {
                throw HuaweiAuthenticationError.missingSecretKey
            }
            guard let storedMode = try credentials.verifiedAuthenticationMode(
                accountID: accountID,
                deviceAddress: deviceAddress
            ) else {
                throw HuaweiCredentialLifecycleError.authenticationModeUnavailable
            }
            guard storedMode == authenticationMode else {
                throw HuaweiCredentialLifecycleError.credentialModeMismatch
            }
            guard let credential = try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) else {
                throw HuaweiAuthenticationError.missingSecretKey
            }
            let reconnectExchange = try HuaweiHiChainClassicExchange(
                operationCode: 0x02,
                requestID: requestID(),
                selfAuthID: clientIdentity.securityNegotiationUUID,
                baseKey: credential,
                random: random
            )
            return try runOperation(reconnectExchange, using: session, overallDeadline: overallDeadline)
        }
    }
}

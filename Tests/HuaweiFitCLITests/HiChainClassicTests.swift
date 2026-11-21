import CryptoKit
import Foundation
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

private enum MockClassicHiChainPeerError: Error, LocalizedError {
    case malformed(String)

    var errorDescription: String? {
        switch self {
        case .malformed(let part): return "Synthetic HiChain peer rejected malformed \(part)."
        }
    }
}

final class HiChainClassicTests: XCTestCase {
    func testSyntheticClassicHiChainFirstBindPersistsOnlyAfterPeerProofs() throws {
        let clock = ManualHuaweiClock()
        let pin = Data("123456".utf8)
        let peer = MockClassicHiChainPeer(pinCode: pin)
        let transport = InMemoryClassicHiChainTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let lifecycle = HuaweiCredentialLifecycle(store: InMemoryHuaweiCredentialStore())
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0x11, 0x22, 0x33]),
            androidIDBytes: Data(repeating: 0x44, count: 16)
        )
        var randomByte: UInt8 = 0

        let sessionCredential = try HuaweiHiChainClassicFlow.bindOrReconnect(
            intent: .firstBind,
            pinCode: pin,
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            authenticationMode: HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02),
            using: session,
            explicitConsent: true,
            requestID: {
                peer.nextRequestID
            },
            random: { count in
                var bytes = Data()
                for _ in 0..<count {
                    randomByte &+= 1
                    bytes.append(randomByte)
                }
                return bytes
            },
            overallDeadline: 20
        )

        XCTAssertEqual(sessionCredential, peer.expectedFinalCredential)
        // The persisted long-term secret is the op-1 authToken, not this session's key.
        XCTAssertEqual(try lifecycle.verifiedCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ), peer.issuedAuthToken)
        XCTAssertNotEqual(sessionCredential, peer.issuedAuthToken)
        let storedCredentialBeforeReconnect = try XCTUnwrap(lifecycle.verifiedCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ))
        XCTAssertNil(try lifecycle.pendingCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ))
        XCTAssertEqual(peer.operations, [0x01, 0x02])
        XCTAssertEqual(peer.acceptedMessages, [1, 2, 3, 4, 17, 18, 19])

        let reconnectCredential = try HuaweiHiChainClassicFlow.bindOrReconnect(
            intent: .reconnect,
            pinCode: nil,
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            authenticationMode: HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02),
            using: session,
            explicitConsent: true,
            requestID: { peer.nextRequestID },
            random: { count in
                var bytes = Data()
                for _ in 0..<count {
                    randomByte &+= 1
                    bytes.append(randomByte)
                }
                return bytes
            },
            overallDeadline: 20
        )
        XCTAssertEqual(reconnectCredential, peer.expectedFinalCredential)
        XCTAssertEqual(peer.operations, [0x01, 0x02, 0x02])
        XCTAssertEqual(try lifecycle.verifiedCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ), storedCredentialBeforeReconnect)
    }

    func testResumeBindUsesPendingAuthTokenAndPromotesOnlyAfterProofs() throws {
        let clock = ManualHuaweiClock()
        let pin = Data("246810".utf8)
        let peer = MockClassicHiChainPeer(pinCode: pin)
        let transport = InMemoryClassicHiChainTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let lifecycle = HuaweiCredentialLifecycle(store: InMemoryHuaweiCredentialStore())
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0x01, 0x02, 0x03]),
            androidIDBytes: Data(repeating: 0x66, count: 16)
        )
        let mode = HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x04, authenticationMode: 0x04)
        var randomByte: UInt8 = 0
        let random: (Int) throws -> Data = { count in
            var bytes = Data()
            for _ in 0..<count { randomByte &+= 1; bytes.append(randomByte) }
            return bytes
        }

        // Op 1 completes and its token is saved as pending; op 2 is then "interrupted".
        let op1 = try HuaweiHiChainClassicExchange(
            operationCode: 0x01,
            requestID: peer.nextRequestID,
            selfAuthID: identity.securityNegotiationUUID,
            baseKey: try HuaweiHiChainClassicExchange.initialBindBaseKey(pinCode: pin),
            random: random
        )
        let token = try HuaweiHiChainClassicFlow.runOperation(op1, using: session, overallDeadline: 20) { issued in
            try lifecycle.beginRegistration(credential: issued, accountID: "123", deviceAddress: "AA:BB:CC:DD:EE:FF", authenticationMode: mode)
        }
        XCTAssertEqual(token, peer.issuedAuthToken)
        XCTAssertNil(try lifecycle.verifiedCredential(accountID: "123", deviceAddress: "AA:BB:CC:DD:EE:FF"))

        let resumeTransport = InMemoryClassicHiChainTransport(peer: peer, clock: clock)
        let resumeSession = HuaweiCommandSession(transport: resumeTransport, clock: clock, timeout: 1)
        let sessionKey = try HuaweiHiChainClassicFlow.bindOrReconnect(
            intent: .resumeBind,
            pinCode: nil,
            accountID: "123",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            authenticationMode: mode,
            using: resumeSession,
            explicitConsent: true,
            requestID: { peer.nextRequestID },
            random: random,
            overallDeadline: 20
        )
        XCTAssertEqual(sessionKey, peer.expectedFinalCredential)
        XCTAssertEqual(try lifecycle.verifiedCredential(accountID: "123", deviceAddress: "AA:BB:CC:DD:EE:FF"), peer.issuedAuthToken)
        XCTAssertNil(try lifecycle.pendingCredential(accountID: "123", deviceAddress: "AA:BB:CC:DD:EE:FF"))
        XCTAssertEqual(peer.operations, [0x01, 0x02])
    }

    func testClassicHiChainRejectsBadPeerProofAndPreservesPendingCredentialState() throws {
        let clock = ManualHuaweiClock()
        let pin = Data("654321".utf8)
        let peer = MockClassicHiChainPeer(pinCode: pin, corruptFirstPeerProof: true)
        let transport = InMemoryClassicHiChainTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let store = InMemoryHuaweiCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0xaa, 0xbb, 0xcc]),
            androidIDBytes: Data(repeating: 0x55, count: 16)
        )

        XCTAssertThrowsError(try HuaweiHiChainClassicFlow.bindOrReconnect(
            intent: .firstBind,
            pinCode: pin,
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            authenticationMode: HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02),
            using: session,
            explicitConsent: true,
            requestID: { peer.nextRequestID },
            random: { Data(repeating: 0x61, count: $0) },
            overallDeadline: 20
        )) { error in
            XCTAssertEqual(error as? HuaweiHiChainClassicError, .peerProofRejected)
        }

        XCTAssertTrue(transport.isClosed)
        XCTAssertNil(try lifecycle.pendingCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ))
        XCTAssertNil(try lifecycle.verifiedCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ))
        XCTAssertEqual(peer.operations, [0x01])
    }

    func testReconnectRequiresVerifiedCredentialAndDoesNotStartFirstBind() throws {
        let clock = ManualHuaweiClock()
        let peer = MockClassicHiChainPeer(pinCode: Data("123456".utf8))
        let transport = InMemoryClassicHiChainTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let lifecycle = HuaweiCredentialLifecycle(store: InMemoryHuaweiCredentialStore())
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0x01, 0x02, 0x03]),
            androidIDBytes: Data(repeating: 0x66, count: 16)
        )

        XCTAssertThrowsError(try HuaweiHiChainClassicFlow.bindOrReconnect(
            intent: .reconnect,
            pinCode: nil,
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            authenticationMode: HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02),
            using: session,
            explicitConsent: true,
            requestID: { peer.nextRequestID }
        ))
        XCTAssertTrue(peer.operations.isEmpty)
        XCTAssertTrue(transport.writtenMessages.isEmpty)
    }
}

private final class MockClassicHiChainPeer {
    private struct OperationContext {
        let operationCode: UInt8
        let requestID: Data
        let selfAuthID: Data
        let randSelf: Data
        let seed: Data
        let baseKey: Data
        let randPeer: Data
        let peerAuthID: Data
        let psk: Data
        var sessionKey: Data?
        var challenge: Data?
    }

    private let pinCode: Data
    private let corruptFirstPeerProof: Bool
    private let peerAuthID = Data(repeating: 0xab, count: 16)
    private let randPeer = Data(repeating: 0xcd, count: 16)
    let issuedAuthToken = Data(repeating: 0x73, count: 32)
    private var context: OperationContext?
    private var authTokenIssued = false
    private(set) var operations: [UInt8] = []
    private(set) var acceptedMessages: [Int] = []
    private(set) var expectedFinalCredential: Data?
    var nextRequestID: UInt64 { UInt64(100 + operations.count) }

    init(pinCode: Data, corruptFirstPeerProof: Bool = false) {
        self.pinCode = pinCode
        self.corruptFirstPeerProof = corruptFirstPeerProof
    }

    func receive(_ message: HuaweiMessage) throws -> Data {
        guard message.serviceID == 0x01, message.commandID == 0x28 else {
            throw MockWatchError.forbiddenCommand(service: message.serviceID, command: message.commandID)
        }
        let tlv = try HuaweiTLV.parse(message.payload)
        guard let jsonData = tlv.firstValue(for: 0x01),
              let requestID = tlv.firstValue(for: 0x03), requestID.count == 8,
              let operationData = tlv.firstValue(for: 0x02), operationData.count == 1,
              let value = try JSONSerialization.jsonObject(with: jsonData) as? [String: Any],
              let payload = value["payload"] as? [String: Any],
              let messageID = value["message"] as? Int else {
            throw MockClassicHiChainPeerError.malformed("request envelope")
        }
        let operation = operationData[0]
        acceptedMessages.append(messageID)

        if messageID == 1 || messageID == 17 {
            guard let selfAuthIDHex = payload["peerAuthId"] as? String,
                  let randSelfHex = payload["isoSalt"] as? String,
                  let seedHex = payload["seed"] as? String else {
                throw MockClassicHiChainPeerError.malformed("step-one payload")
            }
            let selfAuthID = try decodeHex(selfAuthIDHex)
            let randSelf = try decodeHex(randSelfHex)
            let seed = try decodeHex(seedHex)
            let baseKey: Data
            if operation == 0x01 {
                let pinHex = pinCode.map { String(format: "%02X", $0) }.joined()
                baseKey = Data(SHA256.hash(data: Data(pinHex.utf8)))
            } else {
                // Gadgetbridge: every op-2 (bind right after op-1, and later reconnects) uses the
                // op-1 authToken stored as "authkey" as the PSK base.
                guard authTokenIssued else { throw MockWatchError.commandOutOfOrder }
                baseKey = issuedAuthToken
            }
            let psk = hmac(key: baseKey, message: seed)
            context = OperationContext(
                operationCode: operation,
                requestID: requestID,
                selfAuthID: selfAuthID,
                randSelf: randSelf,
                seed: seed,
                baseKey: baseKey,
                randPeer: randPeer,
                peerAuthID: peerAuthID,
                psk: psk
            )
            operations.append(operation)
            let proof = hmac(key: psk, message: randPeer + randSelf + selfAuthID + peerAuthID)
            var responseProof = proof
            if corruptFirstPeerProof && operation == 0x01 { responseProof[responseProof.startIndex] ^= 1 }
            return try jsonResponse(requestID: requestID, type: 0, message: operation == 0x01 ? 1 : 17, body: [
                "isoSalt": hex(randPeer),
                "peerAuthId": hex(peerAuthID),
                "peerUserType": 0,
                "token": hex(responseProof),
            ])
        }

        guard var context, context.operationCode == operation,
              context.requestID == requestID else {
            throw MockWatchError.commandOutOfOrder
        }
        let psk = context.psk

        switch messageID {
        case 2, 18:
            guard let tokenHex = payload["token"] as? String else {
                throw MockClassicHiChainPeerError.malformed("step-two payload")
            }
            let token = try decodeHex(tokenHex)
            let expected = hmac(key: psk, message: context.randSelf + context.randPeer + context.peerAuthID + context.selfAuthID)
            guard token == expected else { throw MockWatchError.invalidClientProof }
            if operation == 0x02 {
                context.sessionKey = deriveSessionKey(psk: psk, salt: context.randSelf + context.randPeer)
            }
            self.context = context
            return try jsonResponse(requestID: requestID, type: 0, message: messageID, body: [
                "returnCodeMac": hex(hmac(key: psk, message: Data([0, 0, 0, 0]))),
            ])
        case 3:
            guard let nonceHex = payload["nonce"] as? String,
                  let encryptedHex = payload["encData"] as? String else {
                throw MockClassicHiChainPeerError.malformed("step-three payload")
            }
            let nonce = try decodeHex(nonceHex)
            let encrypted = try decodeHex(encryptedHex)
            let sessionKey = deriveSessionKey(psk: psk, salt: context.randSelf + context.randPeer)
            let challenge = try openGCM(encrypted, key: sessionKey, nonce: nonce, aad: Data("hichain_iso_exchange".utf8))
            context.sessionKey = sessionKey
            context.challenge = challenge
            self.context = context
            let responseNonce = Data(repeating: 0x39, count: 12)
            let encryptedToken = try sealGCM(issuedAuthToken, key: sessionKey, nonce: responseNonce, aad: challenge)
            authTokenIssued = true
            return try jsonResponse(requestID: requestID, type: 0, message: 3, body: [
                "nonce": hex(responseNonce),
                "encAuthToken": hex(encryptedToken),
            ])
        case 4, 19, 20:
            guard let nonceHex = payload["nonce"] as? String,
                  let encryptedHex = payload["encResult"] as? String else {
                throw MockClassicHiChainPeerError.malformed("step-four encrypted fields")
            }
            guard let sessionKey = context.sessionKey else {
                throw MockClassicHiChainPeerError.malformed("step-four session state")
            }
            let nonce = try decodeHex(nonceHex)
            let encrypted = try decodeHex(encryptedHex)
            let plaintext = try openGCM(encrypted, key: sessionKey, nonce: nonce, aad: Data("hichain_iso_result".utf8))
            guard plaintext == Data([0, 0, 0, 0]) else { throw MockWatchError.invalidClientProof }
            if operation == 0x02 {
                expectedFinalCredential = deriveReturnedCredential(sessionKey: sessionKey, salt: context.randSelf + context.randPeer)
            }
            return try jsonResponse(requestID: requestID, type: 1, message: messageID, body: [:])
        default:
            throw MockWatchError.commandOutOfOrder
        }
    }

    private func jsonResponse(requestID: Data, type: UInt8, message: Int, body: [String: Any]) throws -> Data {
        var fields: [(tag: UInt8, value: Data)] = [(0x03, requestID)]
        if type == 0 {
            let value: [String: Any] = ["message": message, "payload": body]
            var json = try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
            json.append(0x00) // The real Watch Fit 4 NUL-terminates its HiChain JSON.
            fields.append((0x01, json))
        } else {
            fields.append((0x01, Data("{}".utf8)))
        }
        fields.append((0x04, Data([type])))
        let payload = HuaweiTLV.encode(fields)
        return try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: 0x28, payload: payload)
            .reduce(into: Data()) { $0.append($1) }
    }

    private func deriveSessionKey(psk: Data, salt: Data) -> Data {
        let key = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: psk),
            salt: salt,
            info: Data("hichain_iso_session_key".utf8),
            outputByteCount: 32
        )
        return key.withUnsafeBytes { Data($0) }
    }

    private func deriveReturnedCredential(sessionKey: Data, salt: Data) -> Data {
        let key = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: sessionKey),
            salt: salt,
            info: Data("hichain_return_key".utf8),
            outputByteCount: 32
        )
        return key.withUnsafeBytes { Data($0) }
    }

    private func hmac(key: Data, message: Data) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: message, using: SymmetricKey(data: key)))
    }

    private func sealGCM(_ plaintext: Data, key: Data, nonce: Data, aad: Data) throws -> Data {
        let box = try AES.GCM.seal(plaintext, using: SymmetricKey(data: key), nonce: AES.GCM.Nonce(data: nonce), authenticating: aad)
        return box.ciphertext + box.tag
    }

    private func openGCM(_ encrypted: Data, key: Data, nonce: Data, aad: Data) throws -> Data {
        guard encrypted.count >= 16 else { throw MockClassicHiChainPeerError.malformed("AES-GCM input") }
        let box = try AES.GCM.SealedBox(
            nonce: AES.GCM.Nonce(data: nonce),
            ciphertext: Data(encrypted.dropLast(16)),
            tag: Data(encrypted.suffix(16))
        )
        return try AES.GCM.open(box, using: SymmetricKey(data: key), authenticating: aad)
    }

    private func decodeHex(_ value: String) throws -> Data {
        guard value.count % 2 == 0 else { throw MockClassicHiChainPeerError.malformed("hex field") }
        var output = Data()
        var index = value.startIndex
        while index < value.endIndex {
            let next = value.index(index, offsetBy: 2)
            guard let byte = UInt8(value[index..<next], radix: 16) else {
                throw MockClassicHiChainPeerError.malformed("hex field")
            }
            output.append(byte)
            index = next
        }
        return output
    }

    private func hex(_ data: Data) -> String { data.map { String(format: "%02X", $0) }.joined() }
}

private final class InMemoryClassicHiChainTransport: HuaweiByteTransport {
    private let peer: MockClassicHiChainPeer
    private let clock: ManualHuaweiClock
    private var decoder = HuaweiFrameDecoder()
    private var incoming: [Data] = []
    private(set) var writtenMessages: [(UInt8, UInt8)] = []
    private(set) var isClosed = false

    init(peer: MockClassicHiChainPeer, clock: ManualHuaweiClock) {
        self.peer = peer
        self.clock = clock
    }

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
        for message in try decoder.append(bytes) {
            writtenMessages.append((message.serviceID, message.commandID))
            incoming.append(try peer.receive(message))
        }
    }

    func read(until deadline: TimeInterval) throws -> Data? {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard !incoming.isEmpty else {
            clock.advance(to: deadline)
            return nil
        }
        return incoming.removeFirst()
    }

    func close() { isClosed = true }
}

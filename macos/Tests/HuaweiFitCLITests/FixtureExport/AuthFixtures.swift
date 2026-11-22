import CryptoKit
import Foundation
@testable import HuaweiWatchCore

// Authentication fixtures: complete client/watch transcripts (both directions), credential
// lifecycle events and final credentials for legacy, HiChain Lite and classic HiChain.
// Sources: AuthenticationCoordinatorTests.swift, HiChainClassicTests.swift,
// SessionAndMockTests.swift, AuthenticationAndAccountTests.swift;
// HuaweiPairingCoordinator.swift, HuaweiHiChainClassic.swift, HuaweiAuthentication.swift,
// HuaweiAuthenticationExchanges.swift, HuaweiCredentials.swift.

enum AuthFixtures {
    static func documents() -> [FixtureSuite] {
        [
            classicFirstBind(),
            classicReconnect(),
            classicResumeBind(),
            classicBadProof(),
            hiChainLite(),
            legacy(),
        ]
    }

    private static let accountID = "12345678901234567890"
    private static let address = "AA:BB:CC:DD:EE:FF"
    private static let mode = HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02)

    private static func classicFirstBind() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/AuthFixtures.swift"
        let pin = Data("123456".utf8)
        let peer = ClassicPeer(pinCode: pin)
        let identity = try! HuaweiClientIdentity.make(
            addressSuffix: Data([0x11, 0x22, 0x33]),
            androidIDBytes: Data(repeating: 0x44, count: 16)
        )
        let transport = FixtureTransport()
        transport.rawResponder = { try peer.receive($0) }
        let session = HuaweiCommandSession(transport: transport, clock: transport.clock, timeout: 5)
        let store = RecordingCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let random = FixtureRandom()

        let result = fixtureAttempt {
            try HuaweiHiChainClassicFlow.bindOrReconnect(
                intent: .firstBind,
                pinCode: pin,
                accountID: accountID,
                deviceAddress: address,
                clientIdentity: identity,
                credentials: lifecycle,
                authenticationMode: mode,
                using: session,
                explicitConsent: true,
                requestID: { peer.nextRequestID },
                random: random.closure,
                overallDeadline: nil
            )
        }

        var expected: [String: Any] = [
            "transcript": transport.transcript,
            "credentialEvents": store.events,
            "operations": peer.operations.map(Int.init),
            "acceptedMessages": peer.acceptedMessages,
            "authTokenHex": FixtureJSON.hex(peer.issuedAuthToken),
            "closed": transport.isClosed,
        ]
        if let value = result.value { expected["finalCredentialHex"] = FixtureJSON.hex(value) }
        if let error = result.error { expected["error"] = FixtureErrorKind.fixture(error) }

        let fixtureCase = FixtureCase(
            name: "first-bind-happy-path",
            source: "HiChainClassicTests.testSyntheticClassicHiChainFirstBindPersistsOnlyAfterPeerProofs",
            input: [
                "intent": "firstBind",
                "pinUtf8": "123456",
                "accountID": accountID,
                "deviceAddress": address,
                "clientIdentity": [
                    "syntheticAddress": identity.syntheticAddress,
                    "serial": identity.serial,
                    "androidID": identity.androidID,
                ],
                "authenticationMode": [
                    "path": mode.path.rawValue,
                    "supportType": Int(mode.supportType),
                    "authenticationMode": Int(mode.authenticationMode),
                ],
                "randomCalls": random.calls,
                "peerRandPeerHex": FixtureJSON.hex(Data(repeating: 0xcd, count: 16)),
                "peerAuthIDHex": FixtureJSON.hex(Data(repeating: 0xab, count: 16)),
            ],
            expected: expected
        )
        return FixtureSuite(group: "auth", name: "hichain-classic-first-bind", generatedBy: generatedBy, cases: [fixtureCase])
    }

    private static func classicReconnect() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/AuthFixtures.swift"
        let peer = ClassicPeer(pinCode: Data("123456".utf8), authTokenIssued: true)
        let identity = try! HuaweiClientIdentity.make(
            addressSuffix: Data([0x11, 0x22, 0x33]),
            androidIDBytes: Data(repeating: 0x44, count: 16)
        )
        let store = RecordingCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        try! lifecycle.beginRegistration(
            credential: peer.issuedAuthToken, accountID: accountID, deviceAddress: address, authenticationMode: mode
        )
        _ = try! lifecycle.promotePending(
            accountID: accountID, deviceAddress: address, evidence: .classicHiChainBindProofsVerified
        )
        store.resetEvents()

        let transport = FixtureTransport()
        transport.rawResponder = { try peer.receive($0) }
        let session = HuaweiCommandSession(transport: transport, clock: transport.clock, timeout: 5)
        let random = FixtureRandom()

        let result = fixtureAttempt {
            try HuaweiHiChainClassicFlow.bindOrReconnect(
                intent: .reconnect,
                pinCode: nil,
                accountID: accountID,
                deviceAddress: address,
                clientIdentity: identity,
                credentials: lifecycle,
                authenticationMode: mode,
                using: session,
                explicitConsent: true,
                requestID: { peer.nextRequestID },
                random: random.closure,
                overallDeadline: nil
            )
        }

        var expected: [String: Any] = [
            "transcript": transport.transcript,
            "credentialEvents": store.events,
            "operations": peer.operations.map(Int.init),
            "acceptedMessages": peer.acceptedMessages,
        ]
        if let value = result.value { expected["finalCredentialHex"] = FixtureJSON.hex(value) }
        if let error = result.error { expected["error"] = FixtureErrorKind.fixture(error) }

        let fixtureCase = FixtureCase(
            name: "reconnect-with-verified-token",
            source: "HiChainClassicTests.testSyntheticClassicHiChainFirstBindPersistsOnlyAfterPeerProofs (reconnect half)",
            input: [
                "intent": "reconnect",
                "storedCredentialHex": FixtureJSON.hex(peer.issuedAuthToken),
                "accountID": accountID,
                "deviceAddress": address,
                "authenticationMode": [
                    "path": mode.path.rawValue,
                    "supportType": Int(mode.supportType),
                    "authenticationMode": Int(mode.authenticationMode),
                ],
                "randomCalls": random.calls,
            ],
            expected: expected
        )
        return FixtureSuite(group: "auth", name: "hichain-classic-reconnect", generatedBy: generatedBy, cases: [fixtureCase])
    }

    private static func classicResumeBind() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/AuthFixtures.swift"
        let pin = Data("123456".utf8)
        let peer = ClassicPeer(pinCode: pin)
        let identity = try! HuaweiClientIdentity.make(
            addressSuffix: Data([0x11, 0x22, 0x33]),
            androidIDBytes: Data(repeating: 0x44, count: 16)
        )
        let store = RecordingCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let random = FixtureRandom()

        let op1 = try! HuaweiHiChainClassicExchange(
            operationCode: 0x01,
            requestID: peer.nextRequestID,
            selfAuthID: identity.securityNegotiationUUID,
            baseKey: try! HuaweiHiChainClassicExchange.initialBindBaseKey(pinCode: pin),
            random: random.closure
        )
        let firstTransport = FixtureTransport()
        firstTransport.rawResponder = { try peer.receive($0) }
        let firstSession = HuaweiCommandSession(
            transport: firstTransport, clock: firstTransport.clock, timeout: 5
        )
        let token = try! HuaweiHiChainClassicFlow.runOperation(op1, using: firstSession) { issued in
            try lifecycle.beginRegistration(
                credential: issued, accountID: accountID, deviceAddress: address, authenticationMode: mode
            )
        }

        let transport = FixtureTransport()
        transport.rawResponder = { try peer.receive($0) }
        let session = HuaweiCommandSession(transport: transport, clock: transport.clock, timeout: 5)
        let result = fixtureAttempt {
            try HuaweiHiChainClassicFlow.bindOrReconnect(
                intent: .resumeBind,
                pinCode: nil,
                accountID: accountID,
                deviceAddress: address,
                clientIdentity: identity,
                credentials: lifecycle,
                authenticationMode: mode,
                using: session,
                explicitConsent: true,
                requestID: { peer.nextRequestID },
                random: random.closure,
                overallDeadline: nil
            )
        }
        var expected: [String: Any] = [
            "transcript": firstTransport.transcript + transport.transcript,
            "credentialEvents": store.events,
            "pendingAfterOp1Hex": FixtureJSON.hex(token),
            "operations": peer.operations.map(Int.init),
            "acceptedMessages": peer.acceptedMessages,
        ]
        if let value = result.value { expected["finalCredentialHex"] = FixtureJSON.hex(value) }
        if let error = result.error { expected["error"] = FixtureErrorKind.fixture(error) }

        let fixtureCase = FixtureCase(
            name: "resume-bind-promotes-pending-token",
            source: "HiChainClassicTests.testResumeBindUsesPendingAuthTokenAndPromotesOnlyAfterProofs",
            input: [
                "intent": "resumeBind",
                "pinUtf8": "123456",
                "accountID": accountID,
                "deviceAddress": address,
                "authenticationMode": [
                    "path": mode.path.rawValue,
                    "supportType": Int(mode.supportType),
                    "authenticationMode": Int(mode.authenticationMode),
                ],
                "randomCalls": random.calls,
            ],
            expected: expected
        )
        return FixtureSuite(group: "auth", name: "hichain-classic-resume-bind", generatedBy: generatedBy, cases: [fixtureCase])
    }

    private static func classicBadProof() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/AuthFixtures.swift"
        let pin = Data("123456".utf8)
        let peer = ClassicPeer(pinCode: pin, corruptFirstPeerProof: true)
        let identity = try! HuaweiClientIdentity.make(
            addressSuffix: Data([0xaa, 0xbb, 0xcc]),
            androidIDBytes: Data(repeating: 0x55, count: 16)
        )
        let transport = FixtureTransport()
        transport.rawResponder = { try peer.receive($0) }
        let session = HuaweiCommandSession(transport: transport, clock: transport.clock, timeout: 5)
        let store = RecordingCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let random = FixtureRandom(start: 0x60)

        let result = fixtureAttempt {
            try HuaweiHiChainClassicFlow.bindOrReconnect(
                intent: .firstBind,
                pinCode: pin,
                accountID: accountID,
                deviceAddress: address,
                clientIdentity: identity,
                credentials: lifecycle,
                authenticationMode: mode,
                using: session,
                explicitConsent: true,
                requestID: { peer.nextRequestID },
                random: random.closure,
                overallDeadline: nil
            )
        }
        var expected: [String: Any] = [
            "transcript": transport.transcript,
            "credentialEvents": store.events,
            "operations": peer.operations.map(Int.init),
            "closed": transport.isClosed,
        ]
        if let error = result.error {
            expected["error"] = FixtureErrorKind.fixture(error)
        } else {
            expected["unexpectedSuccess"] = true
        }
        let fixtureCase = FixtureCase(
            name: "bad-peer-proof-is-rejected",
            source: "HiChainClassicTests.testClassicHiChainRejectsBadPeerProofAndPreservesPendingCredentialState",
            input: [
                "intent": "firstBind",
                "pinUtf8": "123456",
                "accountID": accountID,
                "deviceAddress": address,
                "authenticationMode": [
                    "path": mode.path.rawValue,
                    "supportType": Int(mode.supportType),
                    "authenticationMode": Int(mode.authenticationMode),
                ],
                "peerCorruptsFirstProof": true,
                "randomCalls": random.calls,
            ],
            expected: expected
        )
        return FixtureSuite(group: "auth", name: "hichain-classic-bad-proof", generatedBy: generatedBy, cases: [fixtureCase])
    }

    private static func hiChainLite() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/AuthFixtures.swift"
        var cases: [FixtureCase] = []
        let pin = Data("123456".utf8)
        let peer = LitePeer(pinCode: pin)
        let transport = FixtureTransport()
        transport.rawResponder = { try peer.receive($0) }
        let session = HuaweiCommandSession(transport: transport, clock: transport.clock, timeout: 5)
        let store = RecordingCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let identity = try! HuaweiClientIdentity.make(
            addressSuffix: Data([0xa1, 0xb2, 0xc3]),
            androidIDBytes: Data(repeating: 0xd4, count: 16)
        )
        var state = HuaweiPairingStateMachine()
        let random = FixtureRandom()

        let result = fixtureAttempt {
            try HuaweiAuthenticationCoordinator.authenticate(
                using: session,
                state: &state,
                intent: .firstBind,
                accountID: accountID,
                deviceAddress: "11:22:33:44:55:66",
                clientIdentity: identity,
                credentials: lifecycle,
                explicitConsent: true,
                deviceStatusRequired: true,
                legacyBondPolicy: .notRequired,
                phoneModel: "synthetic-test-client",
                requestID: { 2 },
                clientNonce: Data(32..<48),
                random: random.closure,
                overallDeadline: nil
            )
        }
        var expected: [String: Any] = [
            "transcript": transport.transcript,
            "credentialEvents": store.events,
            "receivedCommands": peer.receivedCommands.map(Int.init),
            "stage": state.stage.rawValue,
            "history": state.history.map(\.rawValue),
            "bondedCredentialHex": FixtureJSON.hex(peer.bondedCredential ?? Data()),
        ]
        if let value = result.value {
            expected["connection"] = [
                "authenticationPath": value.authenticationPath.rawValue,
                "supportType": Int(value.supportType),
                "authenticationMode": Int(value.authenticationMode),
                "authenticationVersion": Int(value.authenticationVersion),
                "encryptionMethod": Int(value.encryptionMethod),
                "transactionKeyHex": FixtureJSON.hex(value.transactionKey),
                "encryptionCounter": Int(value.encryptionCounter),
            ]
        }
        if let error = result.error { expected["error"] = FixtureErrorKind.fixture(error) }
        cases.append(FixtureCase(
            name: "lite-first-bind-pin-auth-and-bond",
            source: "AuthenticationCoordinatorTests.testSyntheticHiChainLiteFlowFetchesPINAuthenticatesAndBonds",
            input: [
                "intent": "firstBind",
                "supportType": 0x02,
                "authVersion": 0x01,
                "pinUtf8": "123456",
                "accountID": accountID,
                "deviceAddress": "11:22:33:44:55:66",
                "clientNonceHex": FixtureJSON.hex(Data(32..<48)),
                "authenticationMode": [
                    "path": "hiChainLite",
                    "supportType": 0x02,
                    "authenticationMode": 0x02,
                ],
                "randomCalls": random.calls,
            ],
            expected: expected
        ))

        // Unknown support type stops after link parameters and closes the transport.
        let unknownPeer = LitePeer(pinCode: pin, supportType: 0x05, authVersion: 0x01)
        let unknownTransport = FixtureTransport()
        unknownTransport.rawResponder = { try unknownPeer.receive($0) }
        let unknownSession = HuaweiCommandSession(
            transport: unknownTransport, clock: unknownTransport.clock, timeout: 5
        )
        var unknownState = HuaweiPairingStateMachine()
        let unknown = fixtureAttempt {
            try HuaweiAuthenticationCoordinator.authenticate(
                using: unknownSession,
                state: &unknownState,
                intent: .firstBind,
                accountID: accountID,
                deviceAddress: address,
                clientIdentity: identity,
                credentials: HuaweiCredentialLifecycle(store: RecordingCredentialStore()),
                explicitConsent: true,
                deviceStatusRequired: false,
                legacyBondPolicy: .notRequired,
                phoneModel: "synthetic-test-client",
                requestID: { 2 },
                clientNonce: Data(32..<48),
                random: FixtureRandom().closure,
                overallDeadline: nil
            )
        }
        cases.append(FixtureCase(
            name: "unknown-support-type-stops-before-authentication",
            source: "AuthenticationCoordinatorTests.testConsentAndUnknownSupportModeStopBeforeAuthenticationTraffic",
            input: ["supportType": 0x05, "authVersion": 0x01, "intent": "firstBind"],
            expected: [
                "transcript": unknownTransport.transcript,
                "receivedCommands": unknownPeer.receivedCommands.map(Int.init),
                "stage": unknownState.stage.rawValue,
                "error": unknown.error.map { FixtureErrorKind.fixture($0) } ?? [:],
            ]
        ))
        return FixtureSuite(group: "auth", name: "hichain-lite", generatedBy: generatedBy, cases: cases)
    }

    private static func legacy() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/AuthFixtures.swift"
        var cases: [FixtureCase] = []
        let identity = try! HuaweiClientIdentity.make(
            addressSuffix: Data([0x10, 0x20, 0x30]),
            androidIDBytes: Data(repeating: 0x40, count: 16)
        )

        func run(
            name: String,
            source: String,
            peer: MockHuaweiWatch,
            intent: HuaweiPairingIntent,
            deviceStatusRequired: Bool,
            bondPolicy: HuaweiLegacyBondPolicy
        ) -> FixtureCase {
            let transport = FixtureTransport()
            transport.rawResponder = { try peer.receive($0) }
            let session = HuaweiCommandSession(transport: transport, clock: transport.clock, timeout: 5)
            let store = RecordingCredentialStore()
            let lifecycle = HuaweiCredentialLifecycle(store: store)
            var state = HuaweiPairingStateMachine()
            let random = FixtureRandom()
            let result = fixtureAttempt {
                try HuaweiAuthenticationCoordinator.authenticate(
                    using: session,
                    state: &state,
                    intent: intent,
                    accountID: accountID,
                    deviceAddress: address,
                    clientIdentity: identity,
                    credentials: lifecycle,
                    explicitConsent: true,
                    deviceStatusRequired: deviceStatusRequired,
                    legacyBondPolicy: bondPolicy,
                    phoneModel: "synthetic-test-client",
                    requestID: { 1 },
                    clientNonce: Data(16..<32),
                    random: random.closure,
                    overallDeadline: nil
                )
            }
            var expected: [String: Any] = [
                "transcript": transport.transcript,
                "credentialEvents": store.events,
                "receivedCommands": peer.receivedCommands.map { Int($0.command) },
                "stage": state.stage.rawValue,
                "history": state.history.map(\.rawValue),
                "closed": transport.isClosed,
            ]
            if let value = result.value {
                expected["connection"] = [
                    "authenticationPath": value.authenticationPath.rawValue,
                    "supportType": Int(value.supportType),
                    "authenticationMode": Int(value.authenticationMode),
                    "authenticationVersion": Int(value.authenticationVersion),
                    "encryptionMethod": Int(value.encryptionMethod),
                    "transactionKeyHex": FixtureJSON.hex(value.transactionKey),
                    "encryptionCounter": Int(value.encryptionCounter),
                ]
            }
            if let error = result.error { expected["error"] = FixtureErrorKind.fixture(error) }
            return FixtureCase(
                name: name,
                source: source,
                input: [
                    "intent": intent == .firstBind ? "firstBind" : "reconnect",
                    "supportType": 0x00,
                    "authVersion": 0x01,
                    "accountID": accountID,
                    "deviceAddress": address,
                    "clientNonceHex": FixtureJSON.hex(Data(16..<32)),
                    "deviceStatusRequired": deviceStatusRequired,
                    "bondPolicy": bondPolicy == .required ? "required" : "notRequired",
                    "randomCalls": random.calls,
                ],
                expected: expected
            )
        }

        cases.append(run(
            name: "first-bind-status-auth-and-bond",
            source: "AuthenticationCoordinatorTests.testLegacyCoordinatorPerformsStatusAuthAndBondWithPendingCredential",
            peer: MockHuaweiWatch(
                serverNonce: Data(0..<16),
                authVersion: 0x01,
                supportType: 0x00,
                responseSliceSize: 17,
                expectDeviceStatus: true,
                expectBondAfterAuthentication: true
            ),
            intent: .firstBind,
            deviceStatusRequired: true,
            bondPolicy: .required
        ))

        cases.append(run(
            name: "invalid-peer-proof-closes-session",
            source: "SessionAndMockTests.testInvalidPeerProofStopsAndClosesSession",
            peer: MockHuaweiWatch(sendInvalidProof: true),
            intent: .firstBind,
            deviceStatusRequired: false,
            bondPolicy: .notRequired
        ))

        cases.append(run(
            name: "unknown-auth-version-stops-before-authentication",
            source: "SessionAndMockTests.testUnknownAuthenticationVersionDoesNotFallBackToDefaultCrypto",
            peer: MockHuaweiWatch(authVersion: 0x07),
            intent: .firstBind,
            deviceStatusRequired: false,
            bondPolicy: .notRequired
        ))

        let unsupportedPeer = MockHuaweiWatch(supportType: 0x02)
        let unsupportedTransport = FixtureTransport()
        unsupportedTransport.rawResponder = { try unsupportedPeer.receive($0) }
        let unsupportedSession = HuaweiCommandSession(
            transport: unsupportedTransport, clock: unsupportedTransport.clock, timeout: 5
        )
        let unsupportedResult = fixtureAttempt {
            try HuaweiLegacyAuthenticationFlow.authenticate(
                session: unsupportedSession, clientNonce: Data(16..<32)
            )
        }
        cases.append(FixtureCase(
            name: "unsupported-support-type-stops-after-link-parameters",
            source: "SessionAndMockTests.testUnsupportedPeerModeStopsBeforeAuthentication",
            input: ["supportType": 0x02, "authVersion": 0x01, "intent": "legacyFlow"],
            expected: [
                "transcript": unsupportedTransport.transcript,
                "receivedCommands": unsupportedPeer.receivedCommands.map { Int($0.command) },
                "closed": unsupportedTransport.isClosed,
                "error": unsupportedResult.error.map { FixtureErrorKind.fixture($0) } ?? [:],
            ]
        ))
        return FixtureSuite(group: "auth", name: "legacy", generatedBy: generatedBy, cases: cases)
    }
}

// MARK: - Synthetic peers

/// Independent classic HiChain peer, copied from HiChainClassicTests so the fixture transcript
/// records both sides of the exchange. Nothing here calls the client implementation.
private final class ClassicPeer {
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
    private var authTokenIssued: Bool
    private(set) var operations: [UInt8] = []
    private(set) var acceptedMessages: [Int] = []
    private(set) var expectedFinalCredential: Data?

    var nextRequestID: UInt64 { UInt64(100 + operations.count) }

    init(pinCode: Data, corruptFirstPeerProof: Bool = false, authTokenIssued: Bool = false) {
        self.pinCode = pinCode
        self.corruptFirstPeerProof = corruptFirstPeerProof
        self.authTokenIssued = authTokenIssued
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
            throw MockWatchError.malformedRequest
        }
        let operation = operationData[0]
        acceptedMessages.append(messageID)

        if messageID == 1 || messageID == 17 {
            guard let selfAuthIDHex = payload["peerAuthId"] as? String,
                  let randSelfHex = payload["isoSalt"] as? String,
                  let seedHex = payload["seed"] as? String else {
                throw MockWatchError.malformedRequest
            }
            let selfAuthID = try Self.decodeHex(selfAuthIDHex)
            let randSelf = try Self.decodeHex(randSelfHex)
            let seed = try Self.decodeHex(seedHex)
            let baseKey: Data
            if operation == 0x01 {
                let pinHex = pinCode.map { String(format: "%02X", $0) }.joined()
                baseKey = Data(SHA256.hash(data: Data(pinHex.utf8)))
            } else {
                guard authTokenIssued else { throw MockWatchError.commandOutOfOrder }
                baseKey = issuedAuthToken
            }
            let psk = Self.hmac(key: baseKey, message: seed)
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
            let proof = Self.hmac(key: psk, message: randPeer + randSelf + selfAuthID + peerAuthID)
            var responseProof = proof
            if corruptFirstPeerProof && operation == 0x01 { responseProof[responseProof.startIndex] ^= 1 }
            return try jsonResponse(requestID: requestID, type: 0, message: operation == 0x01 ? 1 : 17, body: [
                "isoSalt": FixtureJSON.hex(randPeer),
                "peerAuthId": FixtureJSON.hex(peerAuthID),
                "peerUserType": 0,
                "token": FixtureJSON.hex(responseProof),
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
                throw MockWatchError.malformedRequest
            }
            let token = try Self.decodeHex(tokenHex)
            let expected = Self.hmac(
                key: psk, message: context.randSelf + context.randPeer + context.peerAuthID + context.selfAuthID
            )
            guard token == expected else { throw MockWatchError.invalidClientProof }
            if operation == 0x02 {
                context.sessionKey = Self.deriveSessionKey(psk: psk, salt: context.randSelf + context.randPeer)
            }
            self.context = context
            return try jsonResponse(requestID: requestID, type: 0, message: messageID, body: [
                "returnCodeMac": FixtureJSON.hex(Self.hmac(key: psk, message: Data([0, 0, 0, 0]))),
            ])
        case 3:
            guard let nonceHex = payload["nonce"] as? String,
                  let encryptedHex = payload["encData"] as? String else {
                throw MockWatchError.malformedRequest
            }
            let nonce = try Self.decodeHex(nonceHex)
            let encrypted = try Self.decodeHex(encryptedHex)
            let sessionKey = Self.deriveSessionKey(psk: psk, salt: context.randSelf + context.randPeer)
            let challenge = try Self.openGCM(
                encrypted, key: sessionKey, nonce: nonce, aad: Data("hichain_iso_exchange".utf8)
            )
            context.sessionKey = sessionKey
            context.challenge = challenge
            self.context = context
            let responseNonce = Data(repeating: 0x39, count: 12)
            let encryptedToken = try Self.sealGCM(
                issuedAuthToken, key: sessionKey, nonce: responseNonce, aad: challenge
            )
            authTokenIssued = true
            return try jsonResponse(requestID: requestID, type: 0, message: 3, body: [
                "nonce": FixtureJSON.hex(responseNonce),
                "encAuthToken": FixtureJSON.hex(encryptedToken),
            ])
        case 4, 19, 20:
            guard let nonceHex = payload["nonce"] as? String,
                  let encryptedHex = payload["encResult"] as? String else {
                throw MockWatchError.malformedRequest
            }
            guard let sessionKey = context.sessionKey else {
                throw MockWatchError.malformedRequest
            }
            let nonce = try Self.decodeHex(nonceHex)
            let encrypted = try Self.decodeHex(encryptedHex)
            let plaintext = try Self.openGCM(
                encrypted, key: sessionKey, nonce: nonce, aad: Data("hichain_iso_result".utf8)
            )
            guard plaintext == Data([0, 0, 0, 0]) else { throw MockWatchError.invalidClientProof }
            if operation == 0x02 {
                expectedFinalCredential = Self.deriveReturnedCredential(
                    sessionKey: sessionKey, salt: context.randSelf + context.randPeer
                )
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
            json.append(0x00)
            fields.append((0x01, json))
        } else {
            fields.append((0x01, Data("{}".utf8)))
        }
        fields.append((0x04, Data([type])))
        let payload = HuaweiTLV.encode(fields)
        return try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: 0x28, payload: payload)
            .reduce(into: Data()) { $0.append($1) }
    }

    private static func deriveSessionKey(psk: Data, salt: Data) -> Data {
        let key = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: psk),
            salt: salt,
            info: Data("hichain_iso_session_key".utf8),
            outputByteCount: 32
        )
        return key.withUnsafeBytes { Data($0) }
    }

    private static func deriveReturnedCredential(sessionKey: Data, salt: Data) -> Data {
        let key = HKDF<SHA256>.deriveKey(
            inputKeyMaterial: SymmetricKey(data: sessionKey),
            salt: salt,
            info: Data("hichain_return_key".utf8),
            outputByteCount: 32
        )
        return key.withUnsafeBytes { Data($0) }
    }

    private static func hmac(key: Data, message: Data) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: message, using: SymmetricKey(data: key)))
    }

    private static func sealGCM(_ plaintext: Data, key: Data, nonce: Data, aad: Data) throws -> Data {
        let box = try AES.GCM.seal(plaintext, using: SymmetricKey(data: key), nonce: AES.GCM.Nonce(data: nonce), authenticating: aad)
        return box.ciphertext + box.tag
    }

    private static func openGCM(_ encrypted: Data, key: Data, nonce: Data, aad: Data) throws -> Data {
        guard encrypted.count >= 16 else { throw MockWatchError.malformedRequest }
        let box = try AES.GCM.SealedBox(
            nonce: AES.GCM.Nonce(data: nonce),
            ciphertext: Data(encrypted.dropLast(16)),
            tag: Data(encrypted.suffix(16))
        )
        return try AES.GCM.open(box, using: SymmetricKey(data: key), authenticating: aad)
    }

    private static func decodeHex(_ value: String) throws -> Data {
        guard value.count % 2 == 0 else { throw MockWatchError.malformedRequest }
        var output = Data()
        var index = value.startIndex
        while index < value.endIndex {
            let next = value.index(index, offsetBy: 2)
            guard let byte = UInt8(value[index..<next], radix: 16) else {
                throw MockWatchError.malformedRequest
            }
            output.append(byte)
            index = next
        }
        return output
    }
}

/// Independent HiChain Lite peer, adapted from AuthenticationCoordinatorTests. It answers the
/// link, DeviceStatus, negotiation, PIN, auth, bond-params and bond commands itself.
private final class LitePeer {
    private let pinCode: Data
    private let supportType: UInt8
    private let authVersion: UInt8
    private let serverNonce = Data(0..<16)
    private var clientNonce = Data()
    private var expectedFirstKey = Data()
    private(set) var receivedCommands: [UInt8] = []
    private(set) var bondedCredential: Data?
    private(set) var authenticated = false

    init(pinCode: Data, supportType: UInt8 = 0x02, authVersion: UInt8 = 0x01) {
        self.pinCode = pinCode
        self.supportType = supportType
        self.authVersion = authVersion
    }

    func receive(_ message: HuaweiMessage) throws -> Data {
        guard message.serviceID == 0x01 else {
            throw MockWatchError.forbiddenCommand(service: message.serviceID, command: message.commandID)
        }
        receivedCommands.append(message.commandID)
        switch message.commandID {
        case 0x01:
            let parameters = HuaweiTLV.encode([
                (0x01, Data([0x02])),
                (0x02, Data([0x00, 0xf4])),
                (0x03, Data([0x00, 0x14])),
                (0x04, Data([0x00, 0x00])),
                (0x05, Data([0x00, authVersion]) + serverNonce),
                (0x07, Data([supportType])),
                (0x08, Data([0x00])),
                (0x09, Data([0x00])),
                (0x0c, Data([0x00])),
            ])
            return try response(command: 0x01, payload: parameters)
        case 0x16:
            return try response(command: 0x16, payload: HuaweiTLV.encode([(0x01, Data([0x00]))]))
        case 0x33:
            let request = try HuaweiTLV.parse(message.payload)
            guard request.firstValue(for: 0x01) == Data([0x02]),
                  request.firstValue(for: 0x05)?.count == 32 else {
                throw MockWatchError.malformedRequest
            }
            return try response(command: 0x33, payload: HuaweiTLV.encode([(0x02, Data([0x01]))]))
        case 0x2c:
            let iv = Data(repeating: 0x5c, count: 16)
            let digestSecret = try HuaweiTransactionCrypto.digestSecret(for: authVersion)
            let encryptedPIN = try HuaweiTransactionCrypto.encrypt(pinCode, key: digestSecret, method: 0x00, iv: iv)
            return try response(command: 0x2c, payload: HuaweiTLV.encode([(0x01, encryptedPIN), (0x02, iv)]))
        case 0x13:
            try validateAuthRequest(message.payload)
            return try response(command: 0x13, payload: HuaweiTLV.encode([
                (0x01, expectedAuthResponse()),
            ]))
        case 0x0f:
            return try response(command: 0x0f, payload: HuaweiTLV.encode([
                (0x01, Data([0x00])),
                (0x09, Data([0x00, 0x00, 0x00, 0x07])),
            ]))
        case 0x0e:
            let request = try HuaweiTLV.parse(message.payload)
            guard let encrypted = request.firstValue(for: 0x06),
                  let iv = request.firstValue(for: 0x07) else {
                throw MockWatchError.malformedRequest
            }
            bondedCredential = try HuaweiTransactionCrypto.decrypt(encrypted, key: expectedFirstKey, method: 0x00, iv: iv)
            authenticated = bondedCredential?.count == 16
            return try response(command: 0x0e, payload: Data())
        default:
            throw MockWatchError.forbiddenCommand(service: message.serviceID, command: message.commandID)
        }
    }

    private func validateAuthRequest(_ payload: Data) throws {
        let fields = try HuaweiTLV.parse(payload)
        guard fields.values.map(\.tag) == [0x01, 0x02, 0x03],
              let challenge = fields.firstValue(for: 0x01),
              let nonceField = fields.firstValue(for: 0x02),
              let algorithm = fields.firstValue(for: 0x03),
              nonceField.count == 18,
              nonceField[0] == 0x00,
              nonceField[1] == authVersion,
              algorithm == Data([0x00]) else {
            throw MockWatchError.malformedRequest
        }
        clientNonce = Data(nonceField.dropFirst(2))
        let doubleNonce = serverNonce + clientNonce
        let challengeMaterial = liteDigest(message: Data([0x01, 0x00]), nonce: doubleNonce)
        guard challenge == Data(challengeMaterial.prefix(32)) else { throw MockWatchError.invalidClientProof }
        expectedFirstKey = Data(challengeMaterial.dropFirst(32).prefix(16))
    }

    private func expectedAuthResponse() -> Data {
        Data(liteDigest(message: Data([0x01, 0x10]), nonce: serverNonce + clientNonce).prefix(32))
    }

    private func liteDigest(message: Data, nonce: Data) -> Data {
        let pinHex = pinCode.map { String(format: "%02X", $0) }.joined()
        let hashedPIN = Data(SHA256.hash(data: Data(pinHex.utf8)))
        var secret = try! HuaweiTransactionCrypto.digestSecret(for: authVersion)
        for index in secret.indices { secret[index] ^= hashedPIN[index] }
        let step = Self.hmac(key: secret + message, message: nonce)
        return Self.hmac(key: step, message: nonce) + step
    }

    private static func hmac(key: Data, message: Data) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: message, using: SymmetricKey(data: key)))
    }

    private func response(command: UInt8, payload: Data) throws -> Data {
        try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: command, payload: payload)
            .reduce(into: Data()) { $0.append($1) }
    }
}

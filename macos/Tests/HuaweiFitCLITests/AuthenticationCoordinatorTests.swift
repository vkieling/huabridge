import Foundation
import XCTest
import CryptoKit
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class AuthenticationCoordinatorTests: XCTestCase {
    func testLegacyCoordinatorPerformsStatusAuthAndBondWithPendingCredential() throws {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(
            serverNonce: Data(0..<16),
            authVersion: 0x01,
            supportType: 0x00,
            responseSliceSize: 17,
            expectDeviceStatus: true,
            expectBondAfterAuthentication: true
        )
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock, chunkPattern: [2, 1, 5])
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let store = InMemoryHuaweiCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0x10, 0x20, 0x30]),
            androidIDBytes: Data(repeating: 0x40, count: 16)
        )
        var state = HuaweiPairingStateMachine()
        var randomByte: UInt8 = 0

        let authenticated = try HuaweiAuthenticationCoordinator.authenticate(
            using: session,
            state: &state,
            intent: .firstBind,
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            explicitConsent: true,
            deviceStatusRequired: true,
            legacyBondPolicy: .required,
            phoneModel: "synthetic-test-client",
            requestID: { 1 },
            clientNonce: Data(16..<32),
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

        XCTAssertEqual(authenticated.authenticationPath, .legacy)
        XCTAssertEqual(authenticated.supportType, 0x00)
        XCTAssertEqual(authenticated.authenticationMode, 0x00)
        XCTAssertEqual(authenticated.authenticationVersion, 0x01)
        XCTAssertEqual(authenticated.encryptionCounter, 8)
        XCTAssertEqual(state.stage, .authenticated)
        XCTAssertEqual(state.history, [.connected, .linkParameters, .deviceStatus, .authenticating, .authenticated])
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01, 0x16, 0x13, 0x0f, 0x0e])
        XCTAssertTrue(peer.authenticated)

        let pending = try XCTUnwrap(lifecycle.pendingCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ))
        XCTAssertEqual(pending.count, 16)
        XCTAssertNil(try lifecycle.verifiedCredential(
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF"
        ))
    }

    func testConsentAndUnknownSupportModeStopBeforeAuthenticationTraffic() throws {
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0x01, 0x02, 0x03]),
            androidIDBytes: Data(repeating: 0x77, count: 16)
        )
        let lifecycle = HuaweiCredentialLifecycle(store: InMemoryHuaweiCredentialStore())

        let consentClock = ManualHuaweiClock()
        let consentPeer = MockHuaweiWatch()
        let consentTransport = InMemoryHuaweiTransport(peer: consentPeer, clock: consentClock)
        let consentSession = HuaweiCommandSession(transport: consentTransport, clock: consentClock, timeout: 1)
        var consentState = HuaweiPairingStateMachine()
        XCTAssertThrowsError(try HuaweiAuthenticationCoordinator.authenticate(
            using: consentSession,
            state: &consentState,
            intent: .firstBind,
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            explicitConsent: false,
            deviceStatusRequired: true,
            legacyBondPolicy: .required,
            phoneModel: "synthetic-test-client",
            requestID: { 1 }
        )) { error in
            XCTAssertEqual(error as? HuaweiPairingCoordinatorError, .explicitConsentRequired)
        }
        XCTAssertTrue(consentPeer.receivedCommands.isEmpty)
        XCTAssertEqual(consentState.stage, .connected)

        let unknownClock = ManualHuaweiClock()
        let unknownPeer = MockHuaweiWatch(supportType: 0x05)
        let unknownTransport = InMemoryHuaweiTransport(peer: unknownPeer, clock: unknownClock)
        let unknownSession = HuaweiCommandSession(transport: unknownTransport, clock: unknownClock, timeout: 1)
        var unknownState = HuaweiPairingStateMachine()
        XCTAssertThrowsError(try HuaweiAuthenticationCoordinator.authenticate(
            using: unknownSession,
            state: &unknownState,
            intent: .firstBind,
            accountID: "12345678901234567890",
            deviceAddress: "AA:BB:CC:DD:EE:FF",
            clientIdentity: identity,
            credentials: lifecycle,
            explicitConsent: true,
            deviceStatusRequired: false,
            legacyBondPolicy: .notRequired,
            phoneModel: "synthetic-test-client",
            requestID: { 1 }
        )) { error in
            XCTAssertEqual(error as? HuaweiAuthenticationError, .unsupportedMode(0x05))
        }
        XCTAssertEqual(unknownPeer.receivedCommands.map(\.command), [0x01])
        XCTAssertEqual(unknownState.stage, .disconnected)
    }

    func testReconnectRefusesStoredCredentialWhenNegotiatedModeDiffers() throws {
        let address = "AA:BB:CC:DD:EE:FF"
        let accountID = "12345678901234567890"
        let lifecycle = HuaweiCredentialLifecycle(store: InMemoryHuaweiCredentialStore())
        try lifecycle.beginRegistration(
            credential: Data(repeating: 0x22, count: 16),
            accountID: accountID,
            deviceAddress: address,
            authenticationMode: HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02)
        )
        _ = try lifecycle.promotePending(
            accountID: accountID,
            deviceAddress: address,
            evidence: .classicHiChainBindProofsVerified
        )

        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(supportType: 0x00)
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0x04, 0x05, 0x06]),
            androidIDBytes: Data(repeating: 0x66, count: 16)
        )
        var state = HuaweiPairingStateMachine()

        XCTAssertThrowsError(try HuaweiAuthenticationCoordinator.authenticate(
            using: session,
            state: &state,
            intent: .reconnect,
            accountID: accountID,
            deviceAddress: address,
            clientIdentity: identity,
            credentials: lifecycle,
            explicitConsent: true,
            deviceStatusRequired: false,
            legacyBondPolicy: .notRequired,
            phoneModel: "synthetic-test-client",
            requestID: { 3 }
        )) { error in
            XCTAssertEqual(error as? HuaweiCredentialLifecycleError, .credentialModeMismatch)
        }
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01])
        XCTAssertEqual(state.stage, .disconnected)
    }

    func testSyntheticHiChainLiteFlowFetchesPINAuthenticatesAndBonds() throws {
        let clock = ManualHuaweiClock()
        let pin = Data("246810".utf8)
        let peer = MockHuaweiHiChainLitePeer(pinCode: pin)
        let transport = InMemoryHiChainLiteTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let lifecycle = HuaweiCredentialLifecycle(store: InMemoryHuaweiCredentialStore())
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0xa1, 0xb2, 0xc3]),
            androidIDBytes: Data(repeating: 0xd4, count: 16)
        )
        var state = HuaweiPairingStateMachine()
        var randomByte: UInt8 = 0

        let authenticated = try HuaweiAuthenticationCoordinator.authenticate(
            using: session,
            state: &state,
            intent: .firstBind,
            accountID: "12345678901234567890",
            deviceAddress: "11:22:33:44:55:66",
            clientIdentity: identity,
            credentials: lifecycle,
            explicitConsent: true,
            deviceStatusRequired: true,
            legacyBondPolicy: .notRequired,
            phoneModel: "synthetic-test-client",
            requestID: { 2 },
            clientNonce: Data(32..<48),
            random: { count in
                var bytes = Data()
                for _ in 0..<count {
                    randomByte &+= 1
                    bytes.append(randomByte)
                }
                return bytes
            },
            overallDeadline: 30
        )

        XCTAssertEqual(authenticated.authenticationPath, .hiChainLite)
        XCTAssertEqual(authenticated.authenticationMode, 0x02)
        XCTAssertEqual(authenticated.encryptionCounter, 8)
        XCTAssertEqual(state.stage, .authenticated)
        XCTAssertEqual(peer.receivedCommands, [0x01, 0x16, 0x33, 0x2c, 0x13, 0x0f, 0x0e])
        XCTAssertTrue(peer.authenticated)
        let pending = try XCTUnwrap(lifecycle.pendingCredential(
            accountID: "12345678901234567890",
            deviceAddress: "11:22:33:44:55:66"
        ))
        XCTAssertEqual(pending, peer.bondedCredential)
        XCTAssertNil(try lifecycle.verifiedCredential(
            accountID: "12345678901234567890",
            deviceAddress: "11:22:33:44:55:66"
        ))
    }
}

private final class MockHuaweiHiChainLitePeer {
    private let serverNonce = Data(0..<16)
    private let authVersion: UInt8 = 0x01
    private let pinCode: Data
    private var clientNonce = Data()
    private var expectedFirstKey = Data()
    private(set) var receivedCommands: [UInt8] = []
    private(set) var bondedCredential: Data?
    private(set) var authenticated = false

    init(pinCode: Data) { self.pinCode = pinCode }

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
                (0x07, Data([0x02])),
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

    /// Independent peer-side HiChain Lite implementation: uppercase hex PIN encoding, XORed
    /// digest secret, HMAC-based branch, then HMAC-SHA256 twice as in the reference.
    private func liteDigest(message: Data, nonce: Data) -> Data {
        let pinHex = pinCode.map { String(format: "%02X", $0) }.joined()
        let hashedPIN = Data(SHA256.hash(data: Data(pinHex.utf8)))
        var secret = Data([0x70, 0xfb, 0x6c, 0x24, 0x03, 0x5f, 0xdb, 0x55,
                           0x2f, 0x38, 0x89, 0x8a, 0xee, 0xde, 0x3f, 0x69])
        for index in secret.indices { secret[index] ^= hashedPIN[index] }
        let step = hmac(key: secret + message, message: nonce)
        return hmac(key: step, message: nonce) + step
    }

    private func hmac(key: Data, message: Data) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: message, using: SymmetricKey(data: key)))
    }

    private func response(command: UInt8, payload: Data) throws -> Data {
        try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: command, payload: payload)
            .reduce(into: Data()) { $0.append($1) }
    }
}

private final class InMemoryHiChainLiteTransport: HuaweiByteTransport {
    private let peer: MockHuaweiHiChainLitePeer
    private let clock: ManualHuaweiClock
    private var decoder = HuaweiFrameDecoder()
    private var incoming: [Data] = []
    private(set) var isClosed = false

    init(peer: MockHuaweiHiChainLitePeer, clock: ManualHuaweiClock) {
        self.peer = peer
        self.clock = clock
    }

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
        for message in try decoder.append(bytes) {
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

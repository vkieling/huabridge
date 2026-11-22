import Foundation
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class SessionAndMockTests: XCTestCase {
    func testLegacyAuthenticationRunsOverFragmentedInMemoryWire() throws {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(serverNonce: Data(0..<16), authVersion: 0x01, responseSliceSize: 8)
        let transport = InMemoryHuaweiTransport(
            peer: peer,
            clock: clock,
            chunkPattern: [1, 2, 5, 3]
        )
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let deterministicNonce = Data(16..<32)

        let result = try HuaweiLegacyAuthenticationFlow.authenticate(session: session, clientNonce: deterministicNonce)

        XCTAssertEqual(result.authenticationVersion, 0x01)
        XCTAssertEqual(result.supportType, 0x00)
        XCTAssertEqual(result.authenticationAlgorithm, 0x00)
        XCTAssertTrue(peer.authenticated)
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01, 0x13])
        XCTAssertEqual(peer.receivedCommands.map(\.service), [0x01, 0x01])
        XCTAssertEqual(clock.now, 0)
        XCTAssertFalse(transport.isClosed)

        session.close()
        XCTAssertTrue(transport.isClosed)
    }

    func testInvalidPeerProofStopsAndClosesSession() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(sendInvalidProof: true)
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        XCTAssertThrowsError(try HuaweiLegacyAuthenticationFlow.authenticate(
            session: session,
            clientNonce: Data(16..<32)
        ))
        XCTAssertTrue(transport.isClosed)
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01, 0x13])
    }

    func testUnsupportedPeerModeStopsBeforeAuthentication() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(supportType: 0x02)
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        XCTAssertThrowsError(try HuaweiLegacyAuthenticationFlow.authenticate(
            session: session,
            clientNonce: Data(16..<32)
        ))
        XCTAssertFalse(peer.authenticated)
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01])
        XCTAssertTrue(transport.isClosed)
    }

    func testMissingSupportTypeIsNotAssumedToBeLegacy() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(supportType: nil)
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        XCTAssertThrowsError(try HuaweiLegacyAuthenticationFlow.authenticate(
            session: session,
            clientNonce: Data(16..<32)
        )) { error in
            XCTAssertEqual(error as? HuaweiAuthenticationError, .malformedResponse("link-parameters response is missing device support type"))
        }
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01])
        XCTAssertFalse(peer.authenticated)
        XCTAssertTrue(transport.isClosed)
    }

    func testUnknownAuthenticationVersionDoesNotFallBackToDefaultCrypto() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(authVersion: 0x07)
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        XCTAssertThrowsError(try HuaweiLegacyAuthenticationFlow.authenticate(
            session: session,
            clientNonce: Data(16..<32)
        )) { error in
            XCTAssertEqual(error as? HuaweiAuthenticationError, .unsupportedAuthenticationVersion(0x07))
        }
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01])
        XCTAssertFalse(peer.authenticated)
        XCTAssertTrue(transport.isClosed)
    }

    func testNoResponseUsesManualClockAndTimesOutWithoutSleeping() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch()
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock, responseDelay: 5)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 0.25)

        XCTAssertThrowsError(try session.request(
            serviceID: 0x01,
            commandID: 0x01,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
        )) { error in
            XCTAssertEqual(error as? HuaweiCommandSessionError, .timeout)
        }
        XCTAssertEqual(clock.now, 0.25)
        XCTAssertTrue(transport.isClosed)
    }

    func testWriteConsumesTheSameOverallRequestDeadline() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch()
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock, writeDelay: 0.3)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 0.25)

        XCTAssertThrowsError(try session.request(
            serviceID: 0x01,
            commandID: 0x01,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
        )) { error in
            XCTAssertEqual(error as? HuaweiCommandSessionError, .timeout)
        }
        XCTAssertEqual(clock.now, 0.3)
        XCTAssertTrue(transport.isClosed)
        XCTAssertTrue(peer.receivedCommands.isEmpty)
    }

    func testUnexpectedResponseStopsInsteadOfBeingQueuedForAnotherRequest() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(unexpectedResponseCommand: 0x77)
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        XCTAssertThrowsError(try session.request(
            serviceID: 0x01,
            commandID: 0x01,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
        )) { error in
            XCTAssertEqual(error as? HuaweiCommandSessionError, .unexpectedMessage(service: 0x01, command: 0x77))
        }
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01])
        XCTAssertTrue(transport.isClosed)
    }

    func testWearStatusPushInSameBatchAsResponseIsIgnored() throws {
        // Observed on the Watch Fit 4: 0x01/0x3D arrives right behind the final HiChain response.
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch(unexpectedResponseCommand: 0x3d)
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        let response = try session.request(
            serviceID: 0x01,
            commandID: 0x01,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
        )
        XCTAssertEqual(response.commandID, 0x01)
        XCTAssertFalse(transport.isClosed)
    }

    func testDuplicateResponsesCloseSession() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch()
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock, duplicateResponses: true)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        XCTAssertThrowsError(try session.request(
            serviceID: 0x01,
            commandID: 0x01,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
        )) { error in
            XCTAssertEqual(error as? HuaweiCommandSessionError, .duplicateResponse)
        }
        XCTAssertTrue(transport.isClosed)
    }

    func testRepeatedCommandIsRejectedBecauseWireHasNoRequestCorrelationID() throws {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch()
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let payload = HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])

        _ = try session.request(serviceID: 0x01, commandID: 0x01, payload: payload)
        XCTAssertThrowsError(try session.request(serviceID: 0x01, commandID: 0x01, payload: payload)) { error in
            XCTAssertEqual(error as? HuaweiCommandSessionError, .ambiguousResponseCorrelation(service: 0x01, command: 0x01))
        }
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x01])
        XCTAssertTrue(transport.isClosed)
    }

    func testPeerRejectsOutOfOrderAndAccountCommands() {
        let clock = ManualHuaweiClock()
        let peer = MockHuaweiWatch()
        let transport = InMemoryHuaweiTransport(peer: peer, clock: clock)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)

        XCTAssertThrowsError(try session.request(serviceID: 0x01, commandID: 0x13, payload: Data()))
        XCTAssertEqual(peer.receivedCommands.map(\.command), [0x13])

        let secondClock = ManualHuaweiClock()
        let secondPeer = MockHuaweiWatch()
        let secondTransport = InMemoryHuaweiTransport(peer: secondPeer, clock: secondClock)
        let secondSession = HuaweiCommandSession(transport: secondTransport, clock: secondClock, timeout: 1)
        XCTAssertThrowsError(try secondSession.request(serviceID: 0x1a, commandID: 0x05, payload: Data()))
        XCTAssertEqual(secondPeer.receivedCommands.map(\.service), [0x1a])
        XCTAssertTrue(secondTransport.isClosed)

        let settingsClock = ManualHuaweiClock()
        let settingsPeer = MockHuaweiWatch()
        let settingsTransport = InMemoryHuaweiTransport(peer: settingsPeer, clock: settingsClock)
        let settingsSession = HuaweiCommandSession(transport: settingsTransport, clock: settingsClock, timeout: 1)
        XCTAssertThrowsError(try settingsSession.request(serviceID: 0x01, commandID: 0x05, payload: Data()))
        XCTAssertEqual(settingsPeer.receivedCommands.map(\.command), [0x05])
        XCTAssertTrue(settingsTransport.isClosed)
    }

    func testInMemoryCredentialStoreIsDeviceScopedAndDoesNotUseKeychain() throws {
        let store = InMemoryHuaweiCredentialStore()
        let firstAddress = "AA:BB:CC:DD:EE:01"
        let secondAddress = "AA:BB:CC:DD:EE:02"
        let syntheticCredential = Data(repeating: 0x5a, count: 16)

        try store.write(syntheticCredential, to: .persistentAuthCredential, deviceAddress: firstAddress)

        XCTAssertEqual(try store.read(.persistentAuthCredential, deviceAddress: firstAddress), syntheticCredential)
        XCTAssertNil(try store.read(.persistentAuthCredential, deviceAddress: secondAddress))
        XCTAssertNil(try store.read(.persistentAuthCredential, deviceAddress: nil))
    }

    func testExplicitCorrelationMatcherAllowsRepeatedMultiStepCommandAndDropsStaleStep() throws {
        let clock = ManualHuaweiClock()
        let transport = ScriptedHuaweiTransport(clock: clock)
        let responseA = try HuaweiFrameEncoder.encode(
            serviceID: 0x01,
            commandID: 0x28,
            payload: HuaweiTLV.encode([(0x01, Data([0xa1]))])
        )[0]
        let responseB = try HuaweiFrameEncoder.encode(
            serviceID: 0x01,
            commandID: 0x28,
            payload: HuaweiTLV.encode([(0x01, Data([0xb2]))])
        )[0]
        transport.enqueue(responseA)
        let session = HuaweiCommandSession(transport: transport, clock: clock, timeout: 1)
        let requestPayload = HuaweiTLV.encode([(0x01, Data([0x01]))])

        let first = try session.request(
            serviceID: 0x01,
            commandID: 0x28,
            payload: requestPayload,
            correlationID: Data([0x01]),
            responseMatcher: { message in
                try HuaweiTLV.parse(message.payload).firstValue(for: 0x01) == Data([0xa1])
            }
        )
        XCTAssertEqual(try HuaweiTLV.parse(first.payload).firstValue(for: 0x01), Data([0xa1]))

        transport.enqueue(responseA + responseB)
        let second = try session.request(
            serviceID: 0x01,
            commandID: 0x28,
            payload: requestPayload,
            correlationID: Data([0x02]),
            responseMatcher: { message in
                try HuaweiTLV.parse(message.payload).firstValue(for: 0x01) == Data([0xb2])
            }
        )
        XCTAssertEqual(try HuaweiTLV.parse(second.payload).firstValue(for: 0x01), Data([0xb2]))
    }

    func testCredentialLifecycleKeepsVerifiedAndInterruptedPendingCredentialsSeparate() throws {
        let store = InMemoryHuaweiCredentialStore()
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let address = "AA:BB:CC:DD:EE:01"
        let secondAddress = "AA:BB:CC:DD:EE:02"
        let accountA = "12345678901234567890"
        let accountB = "98765432109876543210"
        let verified = Data(repeating: 0x11, count: 16)
        let pending = Data(repeating: 0x22, count: 32)

        try lifecycle.beginRegistration(
            credential: verified,
            accountID: accountA,
            deviceAddress: address,
            authenticationMode: HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02)
        )
        XCTAssertEqual(try lifecycle.promotePending(
            accountID: accountA,
            deviceAddress: address,
            evidence: .classicHiChainBindProofsVerified
        ), verified)
        XCTAssertEqual(try lifecycle.verifiedCredential(accountID: accountA, deviceAddress: address), verified)

        XCTAssertEqual(try lifecycle.verifiedCredential(accountID: accountA, deviceAddress: address), verified)
        XCTAssertThrowsError(try lifecycle.beginRegistration(credential: pending, accountID: accountB, deviceAddress: address)) { error in
            XCTAssertEqual(error as? HuaweiCredentialLifecycleError, .accountMismatch)
        }
        XCTAssertNil(try lifecycle.pendingCredential(accountID: accountA, deviceAddress: address))

        let storedMode = HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02)
        try lifecycle.beginRegistration(
            credential: pending,
            accountID: accountB,
            deviceAddress: secondAddress,
            authenticationMode: storedMode
        )
        XCTAssertEqual(try lifecycle.pendingCredential(accountID: accountB, deviceAddress: secondAddress), pending)
        XCTAssertThrowsError(try lifecycle.beginRegistration(credential: Data([1]), accountID: accountB, deviceAddress: secondAddress)) { error in
            XCTAssertEqual(error as? HuaweiCredentialLifecycleError, .pendingCredentialExists)
        }

        XCTAssertEqual(try lifecycle.promotePending(
            accountID: accountB,
            deviceAddress: secondAddress,
            evidence: .classicHiChainBindProofsVerified
        ), pending)
        XCTAssertEqual(try lifecycle.verifiedCredential(accountID: accountB, deviceAddress: secondAddress), pending)
        XCTAssertEqual(try lifecycle.verifiedAuthenticationMode(accountID: accountB, deviceAddress: secondAddress), storedMode)
        XCTAssertNil(try lifecycle.pendingCredential(accountID: accountB, deviceAddress: secondAddress))
        XCTAssertThrowsError(try lifecycle.promotePending(
            accountID: accountA,
            deviceAddress: address,
            evidence: .classicHiChainBindProofsVerified
        )) { error in
            XCTAssertEqual(error as? HuaweiCredentialLifecycleError, .noPendingCredential)
        }

        let liteAddress = "AA:BB:CC:DD:EE:03"
        try lifecycle.beginRegistration(
            credential: pending,
            accountID: accountB,
            deviceAddress: liteAddress,
            authenticationMode: HuaweiStoredAuthenticationMode(path: .hiChainLite, supportType: 0x02, authenticationMode: 0x02)
        )
        XCTAssertThrowsError(try lifecycle.promotePending(
            accountID: accountB,
            deviceAddress: liteAddress,
            evidence: .classicHiChainBindProofsVerified
        )) { error in
            XCTAssertEqual(error as? HuaweiCredentialLifecycleError, .promotionEvidenceDoesNotMatchMode)
        }
        XCTAssertEqual(try lifecycle.pendingCredential(accountID: accountB, deviceAddress: liteAddress), pending)
        XCTAssertNil(try lifecycle.verifiedCredential(accountID: accountB, deviceAddress: liteAddress))
    }
}

private final class ScriptedHuaweiTransport: HuaweiByteTransport {
    private let clock: ManualHuaweiClock
    private var incoming: [Data] = []
    private(set) var isClosed = false

    init(clock: ManualHuaweiClock) { self.clock = clock }

    func enqueue(_ bytes: Data) { incoming.append(bytes) }

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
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

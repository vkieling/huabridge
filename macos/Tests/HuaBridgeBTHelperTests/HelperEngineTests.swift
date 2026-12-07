import XCTest
@testable import HuaBridgeBTHelper

final class HelperEngineTests: XCTestCase {
    func testHelloIsEmittedBeforeAnyRequest() {
        let harness = Harness()
        harness.engine.sendHello()
        XCTAssertEqual(harness.events, [.hello])
    }

    func testPairedDevicesReturnsTheContractFields() throws {
        let harness = Harness()
        harness.backend.pairedResult = [
            HelperDevice(address: "AA:BB:CC:DD:EE:FF", name: "Watch Fit 4", kind: .classic),
            HelperDevice(address: "11:22:33:44:55:66", name: "Phone", kind: .classic),
        ]

        harness.send("paired_devices", id: 3)

        let result = try XCTUnwrap(resultEvent(harness.events, id: 3))
        XCTAssertTrue(result.ok)
        let devices = try XCTUnwrap(result.payload["devices"] as? [[String: Any]])
        XCTAssertEqual(devices.count, 2)
        XCTAssertEqual(devices[0]["address"] as? String, "AA:BB:CC:DD:EE:FF")
        XCTAssertEqual(devices[0]["name"] as? String, "Watch Fit 4")
        XCTAssertEqual(devices[0]["kind"] as? String, "classic")
        XCTAssertEqual(harness.backend.pairedCalls, 1)
    }

    func testScanForwardsTheTimeoutInSeconds() throws {
        let harness = Harness()
        harness.backend.scanResult = [HelperDevice(address: "AA:BB:CC:DD:EE:FF", name: "Watch", kind: .classic)]

        harness.send("scan", id: 4, fields: ["timeout_ms": 2_500])

        XCTAssertEqual(harness.backend.scanCalls, [2.5])
        let result = try XCTUnwrap(resultEvent(harness.events, id: 4))
        XCTAssertTrue(result.ok)
        XCTAssertEqual((result.payload["devices"] as? [[String: Any]])?.count, 1)
    }

    func testScanUsesItsDefaultTimeoutWhenNoneIsGiven() throws {
        let harness = Harness()
        harness.send("scan", id: 5)
        XCTAssertEqual(harness.backend.scanCalls, [HelperProtocol.defaultScanTimeout])
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 5)).ok)
    }

    func testServicesForwardsAddressAndOmitsAbsentOptionalFields() throws {
        let harness = Harness()
        harness.backend.servicesResult = [
            HelperService(uuid: "82FF3820-8411-400C-B85A-55BDB32CF060", name: "Huawei", rfcommChannel: 16),
            HelperService(uuid: "00001101-0000-1000-8000-00805F9B34FB", name: nil, rfcommChannel: nil),
        ]

        harness.send("services", id: 6, fields: ["address": "AA:BB:CC:DD:EE:FF", "timeout_ms": 7_000])

        XCTAssertEqual(harness.backend.servicesCalls.count, 1)
        XCTAssertEqual(harness.backend.servicesCalls[0].address, "AA:BB:CC:DD:EE:FF")
        XCTAssertEqual(harness.backend.servicesCalls[0].timeout, 7)
        let result = try XCTUnwrap(resultEvent(harness.events, id: 6))
        let services = try XCTUnwrap(result.payload["services"] as? [[String: Any]])
        XCTAssertEqual(services.count, 2)
        XCTAssertEqual(services[0]["uuid"] as? String, "82FF3820-8411-400C-B85A-55BDB32CF060")
        XCTAssertEqual(services[0]["name"] as? String, "Huawei")
        XCTAssertEqual(services[0]["rfcomm_channel"] as? Int, 16)
        XCTAssertNil(services[1]["name"])
        XCTAssertNil(services[1]["rfcomm_channel"])
    }

    /// A failed bond must reach the client as `pairing_failed`, not as a generic I/O failure: the
    /// caller retries a different way for a pairing problem than for a broken channel.
    func testABondFailureIsReportedAsPairingFailed() throws {
        let harness = Harness()
        harness.backend.bondResult = .failure(.pairingFailed(0x0000_0004))

        harness.send("bond", id: 7, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 7))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .pairingFailed)
        XCTAssertEqual(harness.backend.bondCalls.count, 1)
    }

    func testDiagnoseReturnsTheBackendFieldsWithoutOpeningAChannel() throws {
        let harness = Harness()
        harness.backend.diagnosis = [
            "bluetoothAuthorization": "allowedAlways",
            "controllerPowered": true,
            "pairedDeviceCount": 1,
            "foundInPairedDevices": true,
            "isPaired": true,
            "isConnected": false,
            "classOfDevice": "0x000000",
            "cachedServiceCount": 9,
            "cachedServiceNames": ["Huawei Watch"],
            "cachedHuaweiRecord": true,
            "cachedHuaweiRFCOMMChannel": 16,
        ]

        harness.send("diagnose", id: 8, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        XCTAssertEqual(harness.backend.diagnoseCalls, ["AA:BB:CC:DD:EE:FF"])
        XCTAssertTrue(harness.backend.openCalls.isEmpty)
        let result = try XCTUnwrap(resultEvent(harness.events, id: 8))
        let diagnosis = try XCTUnwrap(result.payload["diagnosis"] as? [String: Any])
        XCTAssertEqual(diagnosis["bluetoothAuthorization"] as? String, "allowedAlways")
        XCTAssertEqual(diagnosis["isPaired"] as? Bool, true)
        XCTAssertEqual(diagnosis["cachedHuaweiRFCOMMChannel"] as? Int, 16)
    }

    func testOpenReportsMTUAndForwardsDefaultUUID() throws {
        let harness = Harness()
        harness.backend.openResult = .success(666)

        harness.send("open", id: 10, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 10))
        XCTAssertTrue(result.ok)
        XCTAssertEqual(result.payload["mtu"] as? Int, 666)
        XCTAssertTrue(harness.engine.isOpen)
        XCTAssertEqual(harness.backend.openCalls.count, 1)
        XCTAssertEqual(harness.backend.openCalls[0].serviceUUIDBytes, HelperProtocol.huaweiServiceUUIDBytes)
        XCTAssertNil(harness.backend.openCalls[0].channel)
        XCTAssertEqual(harness.backend.openCalls[0].timeout, 12)
    }

    func testOpenForwardsExplicitChannelAndTimeout() throws {
        let harness = Harness()
        harness.send("open", id: 11, fields: [
            "address": "AA:BB:CC:DD:EE:FF",
            "channel": 16,
            "timeout_ms": 4_000,
        ])

        XCTAssertEqual(harness.backend.openCalls[0].channel, 16)
        XCTAssertEqual(harness.backend.openCalls[0].timeout, 4)
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 11)).ok)
    }

    func testOpenForwardsAnExplicitNonHuaweiUUID() throws {
        let harness = Harness()
        harness.backend.openResult = .success(101)

        harness.send("open", id: 12, fields: [
            "address": "AA:BB:CC:DD:EE:FF",
            "uuid": "00001101-0000-1000-8000-00805F9B34FB",
        ])

        let expected: [UInt8] = [
            0x00, 0x00, 0x11, 0x01, 0x00, 0x00, 0x10, 0x00,
            0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb,
        ]
        XCTAssertEqual(harness.backend.openCalls[0].serviceUUIDBytes, expected)
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 12)).ok)
    }

    func testSecondOpenIsBusyAndDoesNotReachTheBackend() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.send("open", id: 2, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        XCTAssertEqual(harness.backend.openCalls.count, 1)
        let result = try XCTUnwrap(resultEvent(harness.events, id: 2))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .busy)
    }

    func testOpenPermissionFailureIsReportedAsPermissionDenied() throws {
        let harness = Harness()
        harness.backend.openResult = .failure(.permissionDenied)

        harness.send("open", id: 12, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 12))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .permissionDenied)
        XCTAssertFalse(harness.engine.isOpen)
        XCTAssertEqual(harness.events.filter { $0 == .closed(reason: .error) }.count, 0)
    }

    /// A failed or timed-out open can leave a connected channel behind: IOBluetooth completes the
    /// async open after the backend gave up (the 2026-11-23 stray-helper bug). The helper must
    /// close it instead of keeping RFCOMM for a session nobody waits for.
    func testAFailedOpenClosesTheChannelThatConnectedAnyway() throws {
        let harness = Harness()
        harness.backend.openResult = .failure(.timeout)
        harness.backend.openFailureLeavesChannelOpen = true

        harness.send("open", id: 14, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 14))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .timeout)
        XCTAssertFalse(harness.engine.isOpen, "the engine must not report an open channel")
        XCTAssertEqual(harness.backend.closeCalls, 1, "the late channel is closed")
        XCTAssertFalse(harness.backend.isOpen)
    }

    func testWriteBeforeOpenIsNotOpen() throws {
        let harness = Harness()
        harness.send("write", id: 13, fields: ["b64": "AQID"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 13))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .notOpen)
        XCTAssertTrue(harness.backend.writes.isEmpty)
    }

    func testWriteAfterOpenSendsTheDecodedBytesWithTheCommandTimeout() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.send("write", id: 2, fields: ["b64": "AQIDBA=="])

        XCTAssertEqual(harness.backend.writes, [Data([1, 2, 3, 4])])
        XCTAssertEqual(harness.backend.writeTimeouts, [3])
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
    }

    /// The opt-in metrics ride on the existing successful `write` result: no new event type, and
    /// durations/counts only.
    func testOptInWriteTimingIsAdditiveOnTheExistingResult() throws {
        let harness = Harness(timingEnabled: true)
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.backend.nextWriteStatistics = HelperWriteStatistics(fragmentDuration: 0.012, fragments: 3)
        harness.send("write", id: 2, fields: ["b64": "AQID"])

        // The engine accepted the write at 1000; the RFCOMM window ends 2.5 ms later.
        harness.now = 1_002.5
        harness.backend.completeHeldWrite(.success(()))

        let result = try XCTUnwrap(resultEvent(harness.events, id: 2))
        XCTAssertTrue(result.ok)
        XCTAssertEqual(resultEvent(harness.events, id: 2)?.failure, nil)
        let timing = try XCTUnwrap(result.payload["timing"] as? [String: Any])
        XCTAssertEqual(timing["command_us"] as? Int, 2_500_000)
        XCTAssertEqual(timing["fragment_us"] as? Int, 12_000)
        XCTAssertEqual(timing["fragments"] as? Int, 3)
        XCTAssertEqual(resultCount(harness.events, id: 2), 1, "timing never adds an event")
    }

    func testWriteTimingIsAbsentWithoutTheSwitch() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.nextWriteStatistics = HelperWriteStatistics(fragmentDuration: 0.012, fragments: 3)
        harness.send("write", id: 2, fields: ["b64": "AQID"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 2))
        XCTAssertTrue(result.ok)
        XCTAssertNil(result.payload["timing"], "a normal helper result is unchanged")
    }

    func testAWriteFailureCarriesNoTimingObject() throws {
        let harness = Harness(timingEnabled: true)
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.writeError = .timeout
        harness.send("write", id: 2, fields: ["b64": "AQID"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 2))
        XCTAssertFalse(result.ok)
        XCTAssertNil(result.payload["timing"])
    }

    func testWriteResultWaitsForTheBackendCompletion() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true

        harness.send("write", id: 2, fields: ["b64": "AQID"])

        XCTAssertEqual(harness.backend.writes.count, 1)
        XCTAssertNil(resultEvent(harness.events, id: 2), "no result before the fragments complete")
        harness.backend.completeHeldWrite(.success(()))
        XCTAssertTrue(resultEvent(harness.events, id: 2)?.ok == true)
        XCTAssertEqual(resultCount(harness.events, id: 2), 1)
    }

    func testOverlappingWritesAreSerialisedInRequestOrder() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true

        harness.send("write", id: 2, fields: ["b64": "AQID"])
        harness.send("write", id: 3, fields: ["b64": "BAUG"])

        XCTAssertEqual(harness.backend.writes, [Data([1, 2, 3])], "only one write is submitted")
        XCTAssertNil(resultEvent(harness.events, id: 2))
        XCTAssertNil(resultEvent(harness.events, id: 3))

        harness.backend.completeHeldWrite(.success(()))
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
        XCTAssertEqual(harness.backend.writes, [Data([1, 2, 3]), Data([4, 5, 6])])
        XCTAssertNil(resultEvent(harness.events, id: 3))

        harness.backend.completeHeldWrite(.success(()))
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 3)).ok)
    }

    func testQueuedWritePastItsAcceptanceDeadlineTimesOutWithoutTouchingTheBackend() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])
        harness.send("write", id: 3, fields: ["b64": "BAUG"])

        harness.now += 4
        harness.backend.completeHeldWrite(.success(()))

        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
        XCTAssertEqual(try XCTUnwrap(resultEvent(harness.events, id: 3)).failure?.code, .timeout)
        XCTAssertEqual(harness.backend.writes.count, 1, "the expired queued write is never submitted")
    }

    func testWriteTimeoutIsReportedWithoutClosingTheChannel() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.writeError = .timeout

        harness.send("write", id: 2, fields: ["b64": "AQID"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 2))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .timeout)
        XCTAssertTrue(harness.engine.isOpen)
        XCTAssertFalse(harness.events.contains(.closed(reason: .error)))
    }

    func testWriteAfterRemoteCloseReportsIoAndEmitsClosedOnce() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])

        harness.backend.simulateRemoteClose()
        harness.backend.simulateRemoteClose()

        XCTAssertEqual(try XCTUnwrap(resultEvent(harness.events, id: 2)).failure?.code, .io)
        XCTAssertEqual(harness.events.filter { $0 == .closed(reason: .remote) }.count, 1)
        XCTAssertEqual(harness.events.last, .closed(reason: .remote))
        XCTAssertFalse(harness.engine.isOpen)
    }

    func testPartialWriteFailureReportsTheResultBeforeClosedError() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])

        harness.backend.simulateFailureClose(.writeFailure(.io))

        XCTAssertEqual(resultCount(harness.events, id: 2), 1)
        let resultIndex = try XCTUnwrap(harness.events.firstIndex {
            if case .result(let id, _, _, _) = $0 { return id == 2 }
            return false
        })
        XCTAssertEqual(harness.events[resultIndex], .result(
            id: 2,
            ok: false,
            payload: [:],
            failure: HelperFailure(code: .io, message: "The channel closed")
        ))
        XCTAssertEqual(harness.events.suffix(1), [.closed(reason: .error)])
        XCTAssertFalse(harness.events.contains(.error(.io)), "the write result is the failure signal")
    }

    func testCloseDuringAWriteAnswersTheWriteBeforeTheCloseResult() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])

        harness.send("close", id: 3)

        XCTAssertEqual(resultCount(harness.events, id: 2), 1)
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 3)).ok)
        let writeIndex = try XCTUnwrap(harness.events.firstIndex {
            if case .result(let id, _, _, _) = $0 { return id == 2 }
            return false
        })
        let closeIndex = try XCTUnwrap(harness.events.firstIndex {
            if case .result(let id, _, _, _) = $0 { return id == 3 }
            return false
        })
        XCTAssertLessThan(writeIndex, closeIndex)
        XCTAssertEqual(harness.events.suffix(1), [.closed(reason: .local)])
    }

    func testALateCompletionFromAClosedSessionCannotFinishAReopenedWrite() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])
        harness.send("close", id: 3)

        harness.send("open", id: 4, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.send("write", id: 2, fields: ["b64": "BAUG"])
        XCTAssertEqual(resultCount(harness.events, id: 2), 1, "only the aborted write has answered")

        harness.backend.completeAbandonedWrite(.success(()))
        XCTAssertEqual(resultCount(harness.events, id: 2), 1, "the stale success is ignored")

        harness.backend.completeHeldWrite(.success(()))
        XCTAssertEqual(resultCount(harness.events, id: 2), 2)
        guard case let .result(_, ok, _, _) = try XCTUnwrap(harness.results(2).last) else {
            return XCTFail("expected a result")
        }
        XCTAssertTrue(ok)
    }

    func testManySynchronousWriteCompletionsDrainIteratively() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])
        for id in 3...202 {
            harness.send("write", id: id, fields: ["b64": "AQID"])
        }
        harness.backend.writeError = .timeout

        harness.backend.completeHeldWrite(.success(()))

        XCTAssertTrue(try! XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
        for id in 3...202 {
            XCTAssertEqual(resultCount(harness.events, id: id), 1, "id \(id)")
            XCTAssertEqual(resultEvent(harness.events, id: id)?.failure?.code, .timeout)
        }
        XCTAssertEqual(harness.backend.writes.count, 201)
        XCTAssertTrue(harness.engine.isOpen)
    }

    func testManyEmptyWritesDrainIterativelyAfterTheActiveWriteCompletes() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])
        for id in 3...102 {
            harness.send("write", id: id, fields: ["b64": ""])
        }

        harness.backend.completeHeldWrite(.success(()))

        XCTAssertTrue(try! XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
        for id in 3...102 {
            XCTAssertEqual(resultCount(harness.events, id: id), 1, "id \(id)")
            XCTAssertTrue(resultEvent(harness.events, id: id)?.ok == true)
        }
        XCTAssertEqual(harness.backend.writes.count, 101)
    }

    func testManyExpiredQueuedWritesDrainIterativelyAfterTheActiveWriteCompletes() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])
        for id in 3...102 {
            harness.send("write", id: id, fields: ["b64": "AQID"])
        }

        harness.now += 10
        harness.backend.completeHeldWrite(.success(()))

        XCTAssertTrue(try! XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
        for id in 3...102 {
            XCTAssertEqual(resultCount(harness.events, id: id), 1, "id \(id)")
            XCTAssertEqual(resultEvent(harness.events, id: id)?.failure?.code, .timeout)
        }
        XCTAssertEqual(harness.backend.writes.count, 1, "the expired queue never reaches the backend")
    }

    func testEmptyWriteSucceedsWithoutWaitingForAFragment() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        harness.send("write", id: 2, fields: ["b64": ""])

        XCTAssertEqual(harness.backend.writes, [Data()])
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
    }

    func testCloseEmitsResultThenClosedLocalAndIsIdempotent() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.send("close", id: 2)

        XCTAssertEqual(harness.backend.closeCalls, 1)
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 2)).ok)
        XCTAssertEqual(harness.events.suffix(2), [.result(id: 2, ok: true, payload: [:], failure: nil),
                                                  .closed(reason: .local)])
        XCTAssertFalse(harness.engine.isOpen)

        harness.send("close", id: 3)
        XCTAssertEqual(harness.backend.closeCalls, 1)
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 3)).ok)
        XCTAssertEqual(harness.events.last, .closed(reason: .local))
    }

    func testEarlyDataFollowsTheSuccessfulOpenResultInArrivalOrder() {
        let harness = Harness()
        harness.backend.earlyData = [Data([0x01]), Data([0x02, 0x03])]

        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        XCTAssertEqual(harness.backend.startStreamingCalls, 1)
        XCTAssertEqual(harness.events.count, 3)
        XCTAssertEqual(harness.events[0], .result(id: 1, ok: true, payload: ["mtu": 244], failure: nil))
        XCTAssertEqual(harness.events[1], .data(Data([0x01])))
        XCTAssertEqual(harness.events[2], .data(Data([0x02, 0x03])))
    }

    func testEarlyDataIsDiscardedWhenTheOpenFails() {
        let harness = Harness()
        harness.backend.earlyData = [Data([0x01])]
        harness.backend.openResult = .failure(.timeout)
        harness.backend.openFailureLeavesChannelOpen = true

        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        XCTAssertFalse(try! XCTUnwrap(resultEvent(harness.events, id: 1)).ok)
        XCTAssertFalse(harness.events.contains(.data(Data([0x01]))))
        XCTAssertEqual(harness.backend.startStreamingCalls, 0)
        XCTAssertEqual(harness.backend.closeCalls, 1)
    }

    func testDataAfterOpenIsEmittedInArrivalOrderWithoutPolling() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.receive(Data([0x10]))
        harness.backend.receive(Data([0x11, 0x12]))

        XCTAssertEqual(harness.events.suffix(2), [.data(Data([0x10])), .data(Data([0x11, 0x12]))])
    }

    func testRemoteCloseIsEmittedOnceAndStopsLaterData() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        harness.backend.simulateRemoteClose()
        harness.backend.simulateRemoteClose()
        harness.backend.receive(Data([0x01]))

        XCTAssertEqual(harness.events.filter { $0 == .closed(reason: .remote) }.count, 1)
        XCTAssertEqual(harness.events.last, .closed(reason: .remote))
        XCTAssertFalse(harness.engine.isOpen)
    }

    func testReceiveFailureEmitsErrorThenClosedErrorOnce() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        harness.backend.simulateFailureClose(.error(.io))
        harness.backend.simulateFailureClose(.error(.io))

        XCTAssertEqual(harness.events.suffix(2), [.error(.io), .closed(reason: .error)])
        XCTAssertEqual(harness.events.filter { $0 == .error(.io) }.count, 1)
        XCTAssertEqual(harness.events.filter { $0 == .closed(reason: .error) }.count, 1)
        XCTAssertFalse(harness.engine.isOpen)
    }

    func testEarlyRemoteCloseFlushesBufferedDataBeforeTheCloseEvent() {
        let harness = Harness()
        harness.backend.earlyData = [Data([0x01])]
        harness.backend.earlyClose = .remote

        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        XCTAssertEqual(harness.events.suffix(3), [
            .result(id: 1, ok: true, payload: ["mtu": 244], failure: nil),
            .data(Data([0x01])),
            .closed(reason: .remote),
        ])
    }

    func testShutdownWithAWriteInFlightEmitsNothingElse() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.holdsWrites = true
        harness.send("write", id: 2, fields: ["b64": "AQID"])
        let before = harness.events

        harness.engine.shutdown()
        harness.backend.simulateRemoteClose()
        harness.backend.receive(Data([0x01]))

        XCTAssertEqual(harness.events, before, "no result, data or closed event after EOF")
        XCTAssertTrue(harness.engine.eofReached)
        XCTAssertFalse(harness.engine.isOpen)
        XCTAssertEqual(harness.backend.closeCalls, 1)
    }

    func testRequestsAfterShutdownAreIgnored() {
        let harness = Harness()
        harness.engine.shutdown()

        harness.send("paired_devices", id: 9)
        harness.send("close", id: 10)

        XCTAssertTrue(harness.events.isEmpty)
    }

    func testUnknownRequestIsBadRequestAndTheEngineKeepsRunning() throws {
        let harness = Harness()
        harness.send("explode", id: 20)
        harness.send("paired_devices", id: 21)

        let failed = try XCTUnwrap(resultEvent(harness.events, id: 20))
        XCTAssertFalse(failed.ok)
        XCTAssertEqual(failed.failure?.code, .badRequest)
        XCTAssertTrue(try XCTUnwrap(resultEvent(harness.events, id: 21)).ok)
    }

    func testMalformedLineIsBadRequestWithIdZero() throws {
        let harness = Harness()
        harness.engine.handle(line: "this is not json")

        let result = try XCTUnwrap(resultEvent(harness.events, id: 0))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .badRequest)
    }

    func testEveryRequestGetsExactlyOneResult() {
        let harness = Harness()
        harness.send("diagnose", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.send("paired_devices", id: 2)
        harness.send("scan", id: 3)
        harness.send("open", id: 4, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.send("write", id: 5, fields: ["b64": "AQID"])
        harness.send("close", id: 6)

        for id in 1...6 {
            XCTAssertEqual(resultCount(harness.events, id: id), 1, "id \(id)")
        }
    }

    func testShutdownClosesAnOpenChannelAndIsIdempotent() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])

        harness.engine.shutdown()
        XCTAssertEqual(harness.backend.closeCalls, 1)
        XCTAssertTrue(harness.engine.eofReached)
        XCTAssertFalse(harness.engine.isOpen)

        harness.engine.shutdown()
        XCTAssertEqual(harness.backend.closeCalls, 1)
    }

    func testShutdownWithoutAnOpenChannelDoesNotCloseTheBackend() {
        let harness = Harness()
        harness.engine.shutdown()
        XCTAssertEqual(harness.backend.closeCalls, 0)
        XCTAssertTrue(harness.engine.eofReached)
    }
}

import XCTest
@testable import HuaweiBTHelper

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

    func testWriteTimeoutIsReportedWithoutClosingTheChannel() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.writeError = .timeout

        harness.send("write", id: 2, fields: ["b64": "AQID"])

        let result = try XCTUnwrap(resultEvent(harness.events, id: 2))
        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.failure?.code, .timeout)
        XCTAssertTrue(harness.engine.isOpen)
    }

    func testWriteAfterRemoteCloseReportsIoAndEmitsClosed() throws {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.writeError = .closed
        harness.backend.isOpen = false

        harness.send("write", id: 2, fields: ["b64": "AQID"])

        XCTAssertEqual(try XCTUnwrap(resultEvent(harness.events, id: 2)).failure?.code, .io)
        XCTAssertEqual(harness.events.last, .closed(reason: .remote))
        XCTAssertFalse(harness.engine.isOpen)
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

    func testPumpEmitsDataForEveryChunk() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.readResults = [
            .success(Data([0x01])),
            .success(Data([0x02, 0x03])),
            .success(nil),
        ]

        harness.engine.pump()
        harness.engine.pump()
        harness.engine.pump()

        XCTAssertEqual(harness.events.filter {
            if case .data = $0 { return true }
            return false
        }, [.data(Data([0x01])), .data(Data([0x02, 0x03]))])
        XCTAssertEqual(harness.backend.readDeadlines, [1_000.05, 1_000.05, 1_000.05])
    }

    func testPumpReportsRemoteClose() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.readResults = [.failure(.closed)]

        harness.engine.pump()

        XCTAssertEqual(harness.events.last, .closed(reason: .remote))
        XCTAssertFalse(harness.engine.isOpen)
        XCTAssertEqual(harness.events.filter {
            if case .error = $0 { return true }
            return false
        }.count, 0)
    }

    func testPumpReportsIoErrorThenClosedError() {
        let harness = Harness()
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.readResults = [.failure(.io)]

        harness.engine.pump()

        XCTAssertEqual(harness.events.suffix(2), [.error(.io), .closed(reason: .error)])
        XCTAssertFalse(harness.engine.isOpen)
    }

    func testPumpDoesNothingWhileClosed() {
        let harness = Harness()
        harness.engine.pump()
        XCTAssertTrue(harness.events.isEmpty)
        XCTAssertTrue(harness.backend.readDeadlines.isEmpty)
    }

    func testReadDeadlineUsesTheInjectedClockPlusTheWindow() {
        let harness = Harness()
        harness.now = 42
        harness.send("open", id: 1, fields: ["address": "AA:BB:CC:DD:EE:FF"])
        harness.backend.readResults = [.success(nil)]

        harness.engine.pump()

        XCTAssertEqual(harness.backend.readDeadlines, [42.05])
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

import XCTest
@testable import HuaBridgeBTHelper

final class HelperProtocolTests: XCTestCase {
    private func parse(_ object: [String: Any]) -> HelperRequestParse {
        let data = try! JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        return HelperProtocol.parse(line: String(decoding: data, as: UTF8.self))
    }

    private func request(_ object: [String: Any]) -> HelperRequest? {
        guard case let .request(request) = parse(object) else { return nil }
        return request
    }

    private func invalid(_ object: [String: Any]) -> (id: Int, message: String)? {
        guard case let .invalid(id, message) = parse(object) else { return nil }
        return (id, message)
    }

    // MARK: - Events

    func testHelloIsFirstEventAndMatchesTheContract() {
        XCTAssertEqual(
            HelperProtocol.encodeLine(.hello),
            #"{"event":"hello","platform":"macos","version":1}"#
        )
    }

    func testSuccessfulResultLineCarriesPayloadAndNoError() throws {
        let line = HelperProtocol.encodeLine(.result(id: 7, ok: true, payload: ["mtu": 244], failure: nil))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        XCTAssertEqual(object["event"] as? String, "result")
        XCTAssertEqual(object["id"] as? Int, 7)
        XCTAssertEqual(object["ok"] as? Bool, true)
        XCTAssertEqual(object["mtu"] as? Int, 244)
        XCTAssertNil(object["error"])
    }

    /// The optional metrics are a nested object on the existing result, not a new stdout event.
    func testWriteTimingRidesOnTheExistingResultEvent() throws {
        let line = HelperProtocol.encodeLine(.result(
            id: 8,
            ok: true,
            payload: ["timing": ["command_us": 1_500, "fragment_us": 1_200, "fragments": 3]],
            failure: nil
        ))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        XCTAssertEqual(object["event"] as? String, "result")
        XCTAssertEqual(object["ok"] as? Bool, true)
        let timing = try XCTUnwrap(object["timing"] as? [String: Any])
        XCTAssertEqual(timing["command_us"] as? Int, 1_500)
        XCTAssertEqual(timing["fragment_us"] as? Int, 1_200)
        XCTAssertEqual(timing["fragments"] as? Int, 3)
        XCTAssertNil(object["b64"], "timing must not reuse the data event shape")
    }

    func testFailedResultLineCarriesTheErrorCodeAndMessage() throws {
        let failure = HelperFailure(code: .notOpen, message: "No channel is open")
        let line = HelperProtocol.encodeLine(.result(id: -3, ok: false, payload: [:], failure: failure))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        XCTAssertEqual(object["ok"] as? Bool, false)
        XCTAssertEqual(object["id"] as? Int, -3)
        let error = try XCTUnwrap(object["error"] as? [String: Any])
        XCTAssertEqual(error["code"] as? String, "not_open")
        XCTAssertEqual(error["message"] as? String, "No channel is open")
    }

    func testDataClosedAndErrorEventsUseContractFieldNames() throws {
        let data = try XCTUnwrap(JSONSerialization.jsonObject(
            with: Data(HelperProtocol.encodeLine(.data(Data([0x01, 0x02, 0xff]))).utf8)
        ) as? [String: Any])
        XCTAssertEqual(data["event"] as? String, "data")
        XCTAssertEqual(data["b64"] as? String, "AQL/")

        let closed = try XCTUnwrap(JSONSerialization.jsonObject(
            with: Data(HelperProtocol.encodeLine(.closed(reason: .remote)).utf8)
        ) as? [String: Any])
        XCTAssertEqual(closed["event"] as? String, "closed")
        XCTAssertEqual(closed["reason"] as? String, "remote")

        let error = try XCTUnwrap(JSONSerialization.jsonObject(
            with: Data(HelperProtocol.encodeLine(.error(.permissionDenied)).utf8)
        ) as? [String: Any])
        XCTAssertEqual(error["event"] as? String, "error")
        XCTAssertEqual(error["code"] as? String, "permission_denied")
    }

    // MARK: - Requests

    func testEveryRequestKindParses() {
        XCTAssertEqual(request(["id": 1, "request": "diagnose", "address": "AA:BB:CC:DD:EE:FF"])?.kind,
                       .diagnose(address: "AA:BB:CC:DD:EE:FF"))
        XCTAssertEqual(request(["id": 2, "request": "paired_devices"])?.kind, .pairedDevices)
        XCTAssertEqual(request(["id": 3, "request": "scan", "timeout_ms": 2_500])?.kind,
                       .scan(timeout: 2.5))
        XCTAssertEqual(
            request(["id": 4, "request": "services", "address": "AA:BB:CC:DD:EE:FF"])?.kind,
            .services(address: "AA:BB:CC:DD:EE:FF", timeout: HelperProtocol.defaultServicesTimeout)
        )
        XCTAssertEqual(
            request(["id": 7, "request": "bond", "address": "AA:BB:CC:DD:EE:FF"])?.kind,
            .bond(address: "AA:BB:CC:DD:EE:FF", timeout: HelperProtocol.defaultBondTimeout)
        )
        XCTAssertEqual(request(["id": 5, "request": "write", "b64": "AQID"])?.kind, .write(Data([1, 2, 3])))
        XCTAssertEqual(request(["id": 6, "request": "close"])?.kind, .close)
    }

    func testOpenDefaultsToTheHuaweiUUIDAndTheCLITimeout() {
        guard case let .open(address, uuid, channel, timeout)? =
            request(["id": 9, "request": "open", "address": "AA:BB:CC:DD:EE:FF"])?.kind else {
            return XCTFail("expected an open request")
        }
        XCTAssertEqual(address, "AA:BB:CC:DD:EE:FF")
        XCTAssertEqual(uuid, HelperProtocol.huaweiServiceUUIDBytes)
        XCTAssertNil(channel)
        XCTAssertEqual(timeout, 12)
    }

    func testOpenAcceptsExplicitChannelUUIDAndTimeout() {
        guard case let .open(_, uuid, channel, timeout)? = request([
            "id": 10,
            "request": "open",
            "address": "AA:BB:CC:DD:EE:FF",
            "uuid": "82ff3820-8411-400c-b85a-55bdb32cf060",
            "channel": 16,
            "timeout_ms": 8_000,
        ])?.kind else {
            return XCTFail("expected an open request")
        }
        XCTAssertEqual(uuid, HelperProtocol.huaweiServiceUUIDBytes)
        XCTAssertEqual(channel, 16)
        XCTAssertEqual(timeout, 8)
    }

    func testRequestNameAliasesMethodAndCmdAreAccepted() {
        XCTAssertEqual(request(["id": 1, "method": "paired_devices"])?.kind, .pairedDevices)
        XCTAssertEqual(request(["id": 2, "cmd": "close"])?.kind, .close)
    }

    func testMalformedLineIsInvalidWithIdZero() {
        guard case let .invalid(id, message) = HelperProtocol.parse(line: "{not json") else {
            return XCTFail("expected an invalid parse")
        }
        XCTAssertEqual(id, 0)
        XCTAssertFalse(message.isEmpty)
    }

    func testUnknownRequestKeepsTheIdAndIsInvalid() {
        XCTAssertEqual(invalid(["id": 44, "request": "reset_the_watch"])?.id, 44)
    }

    func testMissingIdIsInvalidWithIdZero() {
        XCTAssertEqual(invalid(["request": "paired_devices"])?.id, 0)
    }

    func testMissingRequestNameIsInvalid() {
        XCTAssertNotNil(invalid(["id": 1, "address": "AA:BB:CC:DD:EE:FF"]))
    }

    func testAddressIsRequiredForRequestsThatNeedIt() {
        XCTAssertNotNil(invalid(["id": 1, "request": "diagnose"]))
        XCTAssertNotNil(invalid(["id": 1, "request": "services"]))
        XCTAssertNotNil(invalid(["id": 1, "request": "bond"]))
        XCTAssertNotNil(invalid(["id": 1, "request": "open"]))
        XCTAssertNotNil(invalid(["id": 1, "request": "open", "address": "   "]))
    }

    func testChannelAndTimeoutBoundsAreEnforced() {
        for channel in [0, 31, 16.5] {
            XCTAssertNotNil(invalid([
                "id": 1, "request": "open", "address": "AA:BB:CC:DD:EE:FF", "channel": channel,
            ]), "channel \(channel) should be rejected")
        }
        for timeout in [0, -1, 120_001] {
            XCTAssertNotNil(invalid(["id": 1, "request": "scan", "timeout_ms": timeout]),
                            "timeout \(timeout) should be rejected")
        }
        XCTAssertNotNil(invalid(["id": 1, "request": "scan", "timeout_ms": true]))
    }

    func testInvalidBase64AndUUIDAreRejected() {
        XCTAssertNotNil(invalid(["id": 1, "request": "write", "b64": "%%%"]))
        XCTAssertNotNil(invalid(["id": 1, "request": "write"]))
        XCTAssertNotNil(invalid([
            "id": 1, "request": "open", "address": "AA:BB:CC:DD:EE:FF", "uuid": "not-a-uuid",
        ]))
    }

    func testEmptyWritePayloadIsValidBase64() {
        XCTAssertEqual(request(["id": 1, "request": "write", "b64": ""])?.kind, .write(Data()))
    }

    func testALargeWritePayloadIsAccepted() {
        // The request-line cap bounds the mailbox; the protocol itself adds no payload cap.
        let bytes = Data(repeating: 0x41, count: 3 * 1024 * 1024)
        let payload = bytes.base64EncodedString()
        XCTAssertEqual(
            request(["id": 1, "request": "write", "b64": payload])?.kind,
            .write(bytes)
        )
    }
}

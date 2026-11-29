import HuaBridgeMacBT
import XCTest
@testable import HuaBridgeBTHelper

/// Pure mapping tests: no IOBluetooth objects are created here.
final class BackendMappingTests: XCTestCase {
    func testSixteenByteUUIDIsFormattedCanonically() {
        let bytes = Data([
            0x82, 0xff, 0x38, 0x20, 0x84, 0x11, 0x40, 0x0c,
            0xb8, 0x5a, 0x55, 0xbd, 0xb3, 0x2c, 0xf0, 0x60,
        ])
        XCTAssertEqual(
            IOBluetoothBackend.uuidString(from: bytes),
            "82FF3820-8411-400C-B85A-55BDB32CF060"
        )
    }

    func testShortUUIDsExpandOntoTheBluetoothBaseUUID() {
        XCTAssertEqual(
            IOBluetoothBackend.uuidString(from: Data([0x11, 0x01])),
            "00001101-0000-1000-8000-00805F9B34FB"
        )
        XCTAssertEqual(
            IOBluetoothBackend.uuidString(from: Data([0x00, 0x00, 0x11, 0x01])),
            "00001101-0000-1000-8000-00805F9B34FB"
        )
        XCTAssertNil(IOBluetoothBackend.uuidString(from: Data([0x01])))
    }

    func testBluetoothClientErrorsMapToProtocolCodes() {
        func map(_ error: BluetoothClientError) -> HelperBackendError {
            IOBluetoothBackend.backendError(for: error)
        }

        XCTAssertEqual(map(.deviceNotFound("AA:BB:CC:DD:EE:FF")), .notFound)
        XCTAssertEqual(map(.timeout("opening the RFCOMM channel")), .timeout)
        XCTAssertEqual(map(.sdpCallbackTimeout(timeout: 12, basebandConnectedBefore: false, basebandConnectedAfter: false)), .timeout)
        XCTAssertEqual(map(.sdpQueryStartFailed(kIOReturnError)), .sdpFailed)
        XCTAssertEqual(map(.sdpQueryFailed(kIOReturnError)), .sdpFailed)
        XCTAssertEqual(map(.serviceNotFound), .sdpFailed)
        XCTAssertEqual(map(.channelClosed), .closed)
        XCTAssertEqual(map(.operation("RFCOMM connection", kIOReturnError)), .openFailed)
        XCTAssertEqual(map(.operation("sending a Huawei frame", kIOReturnError)), .io)
        XCTAssertEqual(map(.responseNotReceived), .io)
        XCTAssertEqual(map(.tooManyUnmatchedMessages), .io)
    }

    func testBackendErrorsPassThroughUnchanged() {
        XCTAssertEqual(IOBluetoothBackend.backendError(for: HelperBackendError.busy), .busy)
        XCTAssertEqual(IOBluetoothBackend.backendError(for: HelperBackendError.notOpen), .notOpen)
    }

    func testNonBluetoothErrorsBecomeIo() {
        struct OtherError: Error {}
        XCTAssertEqual(IOBluetoothBackend.backendError(for: OtherError()), .io)
    }

    func testFailureMessagesNeverContainIdentifiersOrPayloads() {
        let messages = [
            HelperBackendError.permissionDenied,
            .notFound,
            .timeout,
            .sdpFailed,
            .openFailed,
            .notOpen,
            .busy,
            .io,
            .closed,
        ].map(\.message)
        for message in messages {
            XCTAssertFalse(message.isEmpty)
            XCTAssertFalse(message.contains("AA:BB"))
            XCTAssertFalse(message.contains("0x"))
        }
    }
}

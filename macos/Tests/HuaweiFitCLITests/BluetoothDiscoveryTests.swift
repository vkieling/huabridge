import IOBluetooth
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class BluetoothDiscoveryTests: XCTestCase {
    func testSDPDelegateExposesAppleDocumentedObjectiveCSelector() throws {
        let lifecycle = BluetoothSDPQueryLifecycle()
        let delegate = BluetoothSDPQueryDelegate(lifecycle: lifecycle)
        let selector = NSSelectorFromString("sdpQueryComplete:status:")

        XCTAssertTrue(delegate.responds(to: selector))
        let device = try XCTUnwrap(IOBluetoothDevice(addressString: "00:00:00:00:00:00"))
        delegate.sdpQueryComplete(device, status: kIOReturnSuccess)
        XCTAssertEqual(lifecycle.snapshot, .completed(kIOReturnSuccess))
    }

    func testFit4LinkParametersWithoutAlgorithmAndEncryptionTagsUseGadgetbridgeDefaults() throws {
        // Tag layout observed from a Watch Fit 4: 01 02 03 04 05 07 09 0d 0f 10 (no 08, no 0c).
        let payload = HuaweiTLV.encode([
            (0x01, Data([0x02])),
            (0x02, Data([0x03, 0xfe])),
            (0x03, Data([0x02, 0x9a])),
            (0x04, Data([0x00, 0x00])),
            (0x05, Data([0x00, 0x01]) + Data(repeating: 0x5a, count: 16)),
            (0x07, Data([0x04])),
            (0x09, Data([0x00])),
            (0x0d, Data([0x00])),
        ])
        let parameters = try HuaweiLinkParameters.parseTyped(payload)
        XCTAssertEqual(parameters.deviceSupportType, 0x04)
        XCTAssertEqual(parameters.authVersion, 0x01)
        XCTAssertEqual(parameters.sliceSize, 1022)
        XCTAssertEqual(parameters.authenticationAlgorithm, 0x00)
        XCTAssertEqual(parameters.encryptionMethod, 0x00)
    }

    func testSDPCompletionIsOneShot() {
        let lifecycle = BluetoothSDPQueryLifecycle()

        XCTAssertEqual(lifecycle.snapshot, .pending)
        XCTAssertTrue(lifecycle.complete(status: kIOReturnSuccess))
        XCTAssertEqual(lifecycle.snapshot, .completed(kIOReturnSuccess))
        XCTAssertTrue(lifecycle.isTerminal)
        XCTAssertFalse(lifecycle.complete(status: kIOReturnError))
        XCTAssertFalse(lifecycle.timeout())
        XCTAssertEqual(lifecycle.snapshot, .completed(kIOReturnSuccess))
    }

    func testSDPTimeoutIgnoresLateCallback() {
        let lifecycle = BluetoothSDPQueryLifecycle()

        XCTAssertTrue(lifecycle.timeout())
        XCTAssertEqual(lifecycle.snapshot, .timedOut)
        XCTAssertFalse(lifecycle.complete(status: kIOReturnSuccess))
        XCTAssertFalse(lifecycle.timeout())
        XCTAssertEqual(lifecycle.snapshot, .timedOut)
    }

    func testSDPCompletionWinsTimeoutRace() {
        let lifecycle = BluetoothSDPQueryLifecycle()

        XCTAssertTrue(lifecycle.complete(status: kIOReturnError))
        XCTAssertFalse(lifecycle.timeout())
        XCTAssertEqual(lifecycle.snapshot, .completed(kIOReturnError))
    }
}

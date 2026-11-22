import IOBluetooth
import XCTest
@testable import HuaweiWatchMacBT

// The Bluetooth-helper-side tests. They used to live in `HuaweiFitCLITests/BluetoothDiscoveryTests.swift`;
// the SDP lifecycle and delegate cases moved here when the Swift CLI was retired. The cases that
// only covered the removed Huawei protocol code (link-parameter parsing) were dropped with it.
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

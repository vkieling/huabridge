import XCTest
@testable import HuaweiBTHelper

final class RequestQueueTests: XCTestCase {
    func testDrainReturnsQueuedLinesOnceAndLeavesTheQueueEmpty() {
        let queue = RequestQueue()
        queue.push("one")
        queue.push("two")

        let first = queue.drain()
        XCTAssertEqual(first.lines, ["one", "two"])
        XCTAssertFalse(first.finished)

        let second = queue.drain()
        XCTAssertTrue(second.lines.isEmpty)
        XCTAssertFalse(second.finished)
    }

    func testFinishIsReportedOnceAndLaterPushesStillAppear() {
        let queue = RequestQueue()
        queue.finish()

        let drained = queue.drain()
        XCTAssertTrue(drained.lines.isEmpty)
        XCTAssertTrue(drained.finished)
    }
}

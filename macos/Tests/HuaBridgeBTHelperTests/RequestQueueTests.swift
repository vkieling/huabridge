import XCTest
@testable import HuaBridgeBTHelper

final class StdinMailboxTests: XCTestCase {
    func testDrainReturnsQueuedLinesOnceInFIFOOrderAndLeavesTheMailboxEmpty() {
        let mailbox = StdinMailbox()
        mailbox.push("one")
        mailbox.push("two")

        let first = mailbox.drain()
        XCTAssertEqual(first.lines, ["one", "two"])
        XCTAssertFalse(first.finished)
        XCTAssertFalse(mailbox.hasPending())

        let second = mailbox.drain()
        XCTAssertTrue(second.lines.isEmpty)
        XCTAssertFalse(second.finished)
    }

    func testFinishIsReportedOnceAndPendingLinesKeepTheirOrder() {
        let mailbox = StdinMailbox()
        mailbox.push("last request")
        mailbox.finish()

        let drained = mailbox.drain()
        XCTAssertEqual(drained.lines, ["last request"])
        XCTAssertTrue(drained.finished)
        XCTAssertTrue(mailbox.hasPending(), "EOF remains pending until the owner exits")
    }

    func testEveryPushAndFinishSignalsTheWakeHandler() {
        var wakes = 0
        let mailbox = StdinMailbox(wake: { wakes += 1 })
        mailbox.push("one")
        mailbox.finish()
        XCTAssertEqual(wakes, 2)
    }
}

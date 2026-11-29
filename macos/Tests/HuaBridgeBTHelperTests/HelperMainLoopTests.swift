import XCTest
@testable import HuaBridgeBTHelper

final class HelperMainLoopTests: XCTestCase {
    /// A real background push wakes a blocked run loop. The nested pushes happen from the
    /// dispatch callback itself, which is the drain boundary this loop must not lose.
    func testBlockedLoopWakesForStdinAndHandlesDispatchTimeSubmissionsInFIFOOrder() {
        let finished = expectation(description: "stdin EOF")
        let lock = NSLock()
        var received: [String] = []
        let mailbox = StdinMailbox()
        let loop = HelperMainLoop(
            mailbox: mailbox,
            onLines: { lines in
                lock.lock()
                received.append(contentsOf: lines)
                lock.unlock()
                for line in lines where line == "one" {
                    mailbox.push("two")
                }
                for line in lines where line == "two" {
                    mailbox.push("three")
                }
                for line in lines where line == "three" {
                    mailbox.finish()
                }
            },
            onEOF: { finished.fulfill() }
        )

        let ready = DispatchSemaphore(value: 0)
        let thread = Thread {
            loop.install()
            ready.signal()
            _ = loop.run()
        }
        thread.start()
        ready.wait()

        // The loop is blocked (or about to block) with no timers and no polling.
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.05) {
            mailbox.push("one")
        }

        wait(for: [finished], timeout: 10)
        lock.lock()
        let snapshot = received
        lock.unlock()
        XCTAssertEqual(snapshot, ["one", "two", "three"])
    }

    func testAnUninstalledLoopFailsInsteadOfBlocking() {
        let mailbox = StdinMailbox()
        mailbox.push(#"{"request":"paired_devices","id":1}"#)
        let loop = HelperMainLoop(
            mailbox: mailbox,
            onLines: { _ in XCTFail("an uninstalled loop must not dispatch") },
            onEOF: { XCTFail("an uninstalled loop must not reach EOF") }
        )

        XCTAssertEqual(loop.run(), 1)
    }

    func testEOFWithAWriteInFlightExitsWithoutWritingAnythingAfterShutdown() {
        let harness = Harness()
        harness.engine.sendHello()
        harness.backend.holdsWrites = true
        let mailbox = StdinMailbox()
        let loop = HelperMainLoop(
            mailbox: mailbox,
            onLines: { lines in
                for line in lines {
                    harness.engine.handle(line: line)
                }
            },
            onEOF: { harness.engine.shutdown() }
        )
        loop.install()

        mailbox.push(#"{"request":"open","id":1,"address":"AA:BB:CC:DD:EE:FF"}"#)
        mailbox.push(#"{"request":"write","id":2,"b64":"AQID"}"#)
        mailbox.finish()

        XCTAssertEqual(loop.run(), 0)
        XCTAssertEqual(harness.events, [
            .hello,
            .result(id: 1, ok: true, payload: ["mtu": 244], failure: nil),
        ], "the in-flight write and the close emit nothing after EOF")
        XCTAssertEqual(harness.backend.closeCalls, 1)
    }

    func testEOFAloneWakesTheLoopAndReturnsSuccess() {
        let finished = expectation(description: "stdin EOF")
        let mailbox = StdinMailbox()
        let loop = HelperMainLoop(
            mailbox: mailbox,
            onLines: { _ in XCTFail("no request was sent") },
            onEOF: { finished.fulfill() }
        )

        let ready = DispatchSemaphore(value: 0)
        let thread = Thread {
            loop.install()
            ready.signal()
            XCTAssertEqual(loop.run(), 0)
        }
        thread.start()
        ready.wait()

        DispatchQueue.global().asyncAfter(deadline: .now() + 0.05) {
            mailbox.finish()
        }

        wait(for: [finished], timeout: 10)
    }
}

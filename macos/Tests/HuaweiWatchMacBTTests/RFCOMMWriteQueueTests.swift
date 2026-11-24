import IOBluetooth
import XCTest
@testable import HuaweiWatchMacBT

/// Fragment/timer seam: no IOBluetooth objects and only synthetic bytes.
final class RFCOMMWriteQueueTests: XCTestCase {
    func testSplitsAtTheMTUInByteOrderAndCompletesOnlyAfterTheLastFragment() {
        let harness = QueueHarness(mtu: 4)
        let completion = harness.write(Data([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]), timeout: 5)

        XCTAssertEqual(harness.writer.submitted, [Data([0, 1, 2, 3])])
        XCTAssertEqual(completion.count, 0)
        harness.writer.complete(0)
        XCTAssertEqual(harness.writer.submitted, [Data([0, 1, 2, 3]), Data([4, 5, 6, 7])])
        XCTAssertEqual(completion.count, 0)
        harness.writer.complete(1)
        XCTAssertEqual(harness.writer.submitted, [
            Data([0, 1, 2, 3]),
            Data([4, 5, 6, 7]),
            Data([8, 9]),
        ])
        XCTAssertEqual(completion.count, 0, "no result before the last fragment completes")

        harness.writer.complete(2)

        XCTAssertEqual(completion.count, 1)
        XCTAssertTrue(completion[0].isSuccess)
        XCTAssertEqual(harness.writer.maximumOutstanding, 1)
    }

    func testTheDeadlineIsScheduledOnceForTheWholeWriteAndNeverPerFragment() {
        let harness = QueueHarness(mtu: 2)
        _ = harness.write(Data([0, 1, 2, 3]), timeout: 7)

        XCTAssertEqual(harness.scheduler.scheduled.count, 1)
        XCTAssertEqual(harness.scheduler.scheduled[0].interval, 7)
        harness.writer.complete(0)
        XCTAssertEqual(harness.scheduler.scheduled.count, 1, "no new timer per fragment")
        harness.writer.complete(1)
        XCTAssertEqual(harness.scheduler.scheduled.count, 1)
        XCTAssertTrue(harness.scheduler.scheduled[0].cancelled)
    }

    func testAnExpiredDeadlineStopsBeforeSubmittingTheNextFragment() {
        let harness = QueueHarness(mtu: 2)
        let completion = harness.write(Data([0, 1, 2, 3]), timeout: 5)

        harness.scheduler.now = 106
        harness.writer.complete(0)

        XCTAssertEqual(harness.writer.submitted, [Data([0, 1])], "the second fragment is never queued")
        XCTAssertEqual(completion.count, 1)
        XCTAssertEqual(completion[0].failureValue?.error, .timeout)
        XCTAssertEqual(completion[0].failureValue?.streamUsable, false)
    }

    func testAFinalCallbackAfterTheDeadlineFailsEvenWhenTheTimerHasNotFired() {
        let harness = QueueHarness(mtu: 2)
        let completion = harness.write(Data([0, 1, 2, 3]), timeout: 5)
        harness.writer.complete(0)

        // The accepted deadline was 105. The run loop's one-shot timer has not run yet, but the
        // final callback arrives after the monotonic deadline.
        harness.scheduler.now = 105
        harness.writer.complete(1)

        XCTAssertEqual(completion.count, 1)
        XCTAssertEqual(completion[0].failureValue?.error, .timeout)
        XCTAssertEqual(completion[0].failureValue?.streamUsable, false)
        XCTAssertEqual(harness.writer.submitted.count, 2)
    }

    func testInlineFragmentCompletionsDoNotRecursePerFragment() {
        let scheduler = ManualWriteScheduler()
        var submitted = 0
        let queue = RFCOMMWriteQueue(mtu: 1, scheduler: scheduler) { _, completion in
            submitted += 1
            completion(kIOReturnSuccess)
            return kIOReturnSuccess
        }
        var result: Result<Void, RFCOMMWriteFailure>?

        queue.write(Data(repeating: 0x5a, count: 4_096), timeout: 5) { result = $0 }

        XCTAssertEqual(submitted, 4_096)
        XCTAssertEqual(result?.isSuccess, true)
        XCTAssertEqual(scheduler.scheduled.count, 1, "one deadline for the whole command")
    }

    func testAnInlineCompletionFailureAfterAnAcceptedFragmentIsNotStreamUsable() {
        let scheduler = ManualWriteScheduler()
        let queue = RFCOMMWriteQueue(mtu: 2, scheduler: scheduler) { _, completion in
            completion(kIOReturnError)
            return kIOReturnSuccess
        }
        var result: Result<Void, RFCOMMWriteFailure>?

        queue.write(Data([0, 1, 2, 3]), timeout: 5) { result = $0 }

        XCTAssertEqual(result?.failureValue?.error, .channel(kIOReturnError))
        XCTAssertEqual(result?.failureValue?.streamUsable, false, "the fragment was accepted")

        var later: Result<Void, RFCOMMWriteFailure>?
        queue.write(Data([4]), timeout: 5) { later = $0 }
        XCTAssertEqual(later?.failureValue?.error, .closed)
    }

    func testInlineFinalCompletionAfterTheDeadlineFails() {
        let scheduler = ManualWriteScheduler()
        var submitted = 0
        let queue = RFCOMMWriteQueue(mtu: 2, scheduler: scheduler) { _, completion in
            submitted += 1
            if submitted == 2 {
                scheduler.now = 106
            }
            completion(kIOReturnSuccess)
            return kIOReturnSuccess
        }
        var result: Result<Void, RFCOMMWriteFailure>?

        queue.write(Data([0, 1, 2, 3]), timeout: 5) { result = $0 }

        XCTAssertEqual(submitted, 2)
        XCTAssertEqual(result?.failureValue?.error, .timeout)
        XCTAssertEqual(result?.failureValue?.streamUsable, false)
    }

    func testTimeoutAfterAPartiallyWrittenCommandPoisonsTheQueueAndIgnoresTheLateCallback() {
        let harness = QueueHarness(mtu: 2)
        let completion = harness.write(Data([0, 1, 2, 3]), timeout: 5)

        harness.scheduler.fire(0)

        XCTAssertEqual(completion.count, 1)
        XCTAssertEqual(completion[0].failureValue?.error, .timeout)
        XCTAssertEqual(completion[0].failureValue?.streamUsable, false)
        harness.writer.complete(0)
        XCTAssertEqual(completion.count, 1, "a late callback does not complete twice")

        let later = harness.write(Data([9]), timeout: 5)
        XCTAssertEqual(later[0].failureValue?.error, .closed)
        XCTAssertEqual(harness.writer.submitted.count, 1, "no new fragment on a poisoned stream")
    }

    func testImmediateQueueFailureOnTheFirstFragmentLeavesTheStreamUsable() {
        let harness = QueueHarness(mtu: 2)
        harness.writer.immediateStatuses = [kIOReturnError]
        let first = harness.write(Data([0, 1]), timeout: 5)

        XCTAssertEqual(first.count, 1)
        XCTAssertEqual(first[0].failureValue?.error, .channel(kIOReturnError))
        XCTAssertEqual(first[0].failureValue?.streamUsable, true)
        XCTAssertTrue(harness.writer.submitted.isEmpty)

        let second = harness.write(Data([2, 3]), timeout: 5)
        XCTAssertEqual(harness.writer.submitted, [Data([2, 3])])
        harness.writer.complete(0)
        XCTAssertTrue(second[0].isSuccess)
    }

    func testAFailureAfterTheFirstFragmentIsNotStreamUsable() {
        let harness = QueueHarness(mtu: 2)
        let completion = harness.write(Data([0, 1, 2, 3]), timeout: 5)

        harness.writer.complete(0, status: kIOReturnError)

        XCTAssertEqual(completion.count, 1)
        XCTAssertEqual(completion[0].failureValue?.error, .channel(kIOReturnError))
        XCTAssertEqual(completion[0].failureValue?.streamUsable, false)
        XCTAssertEqual(harness.writer.submitted.count, 1, "no next fragment after a fragment failure")
    }

    func testAbortCompletesOnceAndIgnoresALateCallback() {
        let harness = QueueHarness(mtu: 2)
        let completion = harness.write(Data([0, 1, 2, 3]), timeout: 5)

        harness.queue.abort()
        XCTAssertEqual(completion.count, 1)
        XCTAssertEqual(completion[0].failureValue?.error, .closed)

        harness.writer.complete(0)
        XCTAssertEqual(completion.count, 1)
        XCTAssertTrue(harness.scheduler.scheduled[0].cancelled)

        let later = harness.write(Data([9]), timeout: 5)
        XCTAssertEqual(later[0].failureValue?.error, .closed)
        XCTAssertEqual(harness.writer.submitted.count, 1)
    }

    func testEmptyWriteCompletesWithoutASubmissionOrTimer() {
        let harness = QueueHarness(mtu: 2)
        let completion = harness.write(Data(), timeout: 5)

        XCTAssertTrue(completion[0].isSuccess)
        XCTAssertTrue(harness.writer.submitted.isEmpty)
        XCTAssertTrue(harness.scheduler.scheduled.isEmpty)
        XCTAssertEqual(harness.queue.lastStatistics, RFCOMMWriteStatistics(fragmentDuration: 0, fragments: 0))
    }

    /// The opt-in statistics observe the existing state machine without changing fragment order,
    /// the one-shot deadline or the completion.
    func testStatisticsCountFragmentsAndTheFirstSubmissionToLastCompletionWindow() {
        let harness = QueueHarness(mtu: 2)
        harness.scheduler.now = 100
        let completion = harness.write(Data([0, 1, 2, 3, 4]), timeout: 5)
        XCTAssertNil(harness.queue.lastStatistics, "no statistics before the command finishes")

        harness.scheduler.now = 101
        harness.writer.complete(0)
        harness.scheduler.now = 102
        harness.writer.complete(1)
        harness.scheduler.now = 103
        harness.writer.complete(2)

        XCTAssertEqual(completion.count, 1)
        XCTAssertTrue(completion[0].isSuccess)
        XCTAssertEqual(harness.writer.maximumOutstanding, 1, "still one fragment at a time")
        XCTAssertEqual(harness.queue.lastStatistics?.fragments, 3)
        XCTAssertEqual(
            harness.queue.lastStatistics?.fragmentDuration ?? -1,
            3,
            accuracy: 0.000_001
        )
    }

    func testAnAbortedQueueDoesNotAffectAFreshQueueAfterReopen() {
        let old = QueueHarness(mtu: 2)
        _ = old.write(Data([0, 1, 2, 3]), timeout: 5)
        old.queue.abort()
        old.writer.complete(0)

        let reopened = QueueHarness(mtu: 2)
        let completion = reopened.write(Data([4, 5, 6]), timeout: 5)
        reopened.writer.complete(0)
        reopened.writer.complete(1)

        XCTAssertTrue(completion[0].isSuccess)
        XCTAssertEqual(reopened.writer.submitted, [Data([4, 5]), Data([6])])
    }
}

private final class QueueHarness {
    final class CompletionLog {
        private let lock = NSLock()
        private var values: [Result<Void, RFCOMMWriteFailure>] = []

        func append(_ result: Result<Void, RFCOMMWriteFailure>) {
            lock.lock()
            values.append(result)
            lock.unlock()
        }

        var count: Int {
            lock.lock()
            defer { lock.unlock() }
            return values.count
        }

        subscript(index: Int) -> Result<Void, RFCOMMWriteFailure> {
            lock.lock()
            defer { lock.unlock() }
            return values[index]
        }
    }

    let scheduler = ManualWriteScheduler()
    let writer = ManualFragmentWriter()
    let queue: RFCOMMWriteQueue

    init(mtu: Int) {
        writer.mtu = mtu
        let scheduler = self.scheduler
        let writer = self.writer
        queue = RFCOMMWriteQueue(mtu: mtu, scheduler: scheduler) { bytes, completion in
            writer.submit(bytes, completion: completion)
        }
    }

    func write(_ data: Data, timeout: TimeInterval) -> CompletionLog {
        let log = CompletionLog()
        queue.write(data, timeout: timeout) { log.append($0) }
        return log
    }
}

private final class ManualFragmentWriter {
    var mtu = 2
    var immediateStatuses: [IOReturn] = []
    private(set) var submitted: [Data] = []
    private(set) var maximumOutstanding = 0
    private var outstanding = 0
    private var completions: [(IOReturn) -> Void] = []

    func submit(_ bytes: Data, completion: @escaping (IOReturn) -> Void) -> IOReturn {
        if !immediateStatuses.isEmpty {
            return immediateStatuses.removeFirst()
        }
        submitted.append(bytes)
        completions.append(completion)
        outstanding += 1
        maximumOutstanding = max(maximumOutstanding, outstanding)
        return kIOReturnSuccess
    }

    func complete(_ index: Int, status: IOReturn = kIOReturnSuccess) {
        guard index < completions.count else {
            XCTFail("no fragment \(index)")
            return
        }
        outstanding = max(0, outstanding - 1)
        completions[index](status)
    }
}

private final class ManualWriteScheduler: RFCOMMWriteScheduler {
    final class Token: RFCOMMWriteDeadline {
        let interval: TimeInterval
        let body: () -> Void
        private(set) var cancelled = false
        private(set) var fired = false

        init(interval: TimeInterval, body: @escaping () -> Void) {
            self.interval = interval
            self.body = body
        }

        func cancel() {
            cancelled = true
        }

        func fire() {
            guard !cancelled, !fired else { return }
            fired = true
            body()
        }
    }

    var now: TimeInterval = 100
    private(set) var scheduled: [Token] = []

    func schedule(after interval: TimeInterval, _ body: @escaping () -> Void) -> RFCOMMWriteDeadline {
        let token = Token(interval: interval, body: body)
        scheduled.append(token)
        return token
    }

    func fire(_ index: Int) {
        guard index < scheduled.count else {
            XCTFail("no timer \(index)")
            return
        }
        scheduled[index].fire()
    }
}

private extension Result where Success == Void, Failure == RFCOMMWriteFailure {
    var isSuccess: Bool {
        if case .success = self { return true }
        return false
    }

    var failureValue: RFCOMMWriteFailure? {
        if case .failure(let failure) = self { return failure }
        return nil
    }
}

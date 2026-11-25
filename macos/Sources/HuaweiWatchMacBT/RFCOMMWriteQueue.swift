import Foundation
import IOBluetooth

/// Fragment count and RFCOMM window for one finished write.
///
/// Optional diagnostics: the helper attaches these to a successful `write` result only when
/// `HUAWEI_FIT_UPLOAD_TIMING=1` is set. They are durations and counts, never bytes or names.
public struct RFCOMMWriteStatistics: Equatable {
    /// First fragment submission to the last fragment completion, in seconds.
    public let fragmentDuration: TimeInterval
    /// Fragments the command was split into; zero for an empty write or a first-fragment failure.
    public let fragments: Int

    public init(fragmentDuration: TimeInterval, fragments: Int) {
        self.fragmentDuration = fragmentDuration
        self.fragments = fragments
    }
}

/// One write split into negotiated-MTU fragments, advanced by IOBluetooth write callbacks.
///
/// The helper's steady state used to split and wait for every fragment inside
/// `HuaweiBluetoothSession.write(_:until:)` (a nested run loop per fragment). This queue keeps the
/// same splitting and one deadline for the whole write, but submits at most one fragment at a
/// time and never polls: a fragment completion, the deadline timer or an abort advances it.
///
/// The fragment submission and the deadline are injected so the state machine can be tested
/// offline, with synthetic bytes only.
public final class RFCOMMWriteQueue {
    /// Queues one fragment for IOBluetooth and returns the immediate `IOReturn`.
    ///
    /// `completion` must be called exactly once after IOBluetooth no longer uses the buffer. It
    /// may be called before this method returns; the queue records that inline completion and
    /// consumes it without recursion.
    public typealias SubmitFragment = (_ bytes: Data, _ completion: @escaping (IOReturn) -> Void) -> IOReturn

    private let mtu: Int
    private let scheduler: RFCOMMWriteScheduler
    private let submitFragment: SubmitFragment
    private var attempt: Attempt?
    /// Set after a failure that may have left bytes on the stream. A later write would append to
    /// a frame whose prefix is already gone, so the queue refuses further work.
    private var poisoned = false
    /// Explicit close/remote close: every later write fails without touching the stream.
    private var closed = false
    /// Timing of the most recently finished write; nil before the first finish.
    ///
    /// Read by `HuaweiBluetoothSession` in the completion it receives, so the helper can attach the
    /// optional metrics without changing the success type of `write`.
    public private(set) var lastStatistics: RFCOMMWriteStatistics?

    public init(
        mtu: Int,
        scheduler: RFCOMMWriteScheduler = RunLoopRFCOMMWriteScheduler(),
        submitFragment: @escaping SubmitFragment
    ) {
        self.mtu = mtu
        self.scheduler = scheduler
        self.submitFragment = submitFragment
    }

    /// Writes `data` as one command. The completion runs once, after the last fragment completes.
    ///
    /// The deadline is accepted once, when this call is made, and is not restarted per fragment.
    /// A failure before any fragment was queued is `streamUsable`; a failure after one was queued
    /// poisons the queue, because restarting on the same RFCOMM stream could corrupt the frame.
    public func write(
        _ data: Data,
        timeout: TimeInterval,
        completion: @escaping (Result<Void, RFCOMMWriteFailure>) -> Void
    ) {
        lastStatistics = nil
        guard !closed else {
            completion(.failure(RFCOMMWriteFailure(error: .closed, streamUsable: false)))
            return
        }
        guard !poisoned else {
            completion(.failure(RFCOMMWriteFailure(error: .closed, streamUsable: false)))
            return
        }
        guard attempt == nil else {
            // The engine serialises writes. This is only a defensive answer for a caller that
            // bypasses it.
            completion(.failure(RFCOMMWriteFailure(error: .busy, streamUsable: true)))
            return
        }
        guard !data.isEmpty else {
            lastStatistics = RFCOMMWriteStatistics(fragmentDuration: 0, fragments: 0)
            completion(.success(()))
            return
        }
        guard mtu > 0 else {
            completion(.failure(RFCOMMWriteFailure(error: .channel(kIOReturnError), streamUsable: true)))
            return
        }

        let attempt = Attempt(
            data: data,
            deadline: scheduler.now + max(0, timeout),
            completion: completion
        )
        self.attempt = attempt
        attempt.timer = scheduler.schedule(after: max(0, timeout)) { [weak self, weak attempt] in
            guard let self, let attempt else { return }
            self.deadlineReached(attempt)
        }
        pump(attempt)
    }

    /// Aborts the current write (if any) and refuses later ones. Used by `close()`.
    public func abort() {
        closed = true
        if let attempt {
            finish(attempt, .failure(RFCOMMWriteFailure(error: .closed, streamUsable: false)))
        }
    }

    // MARK: - State machine

    /// Advances the command without recursion.
    ///
    /// `submitFragment` may call its completion inline (the tests exercise that, and the contract
    /// does not forbid it), so an inline completion is recorded while the submit call is on the
    /// stack and consumed below. Each loop iteration submits at most one fragment; an inline
    /// success loops, a deferred completion is handled by `fragmentCompleted` and re-enters here
    /// after the callback returns. Fragment count therefore does not grow the stack.
    private func pump(_ attempt: Attempt) {
        guard !attempt.pumping else { return }
        attempt.pumping = true
        defer { attempt.pumping = false }

        while !attempt.finished, self.attempt === attempt {
            if attempt.hasOutstandingFragment { return }
            if scheduler.now >= attempt.deadline {
                fail(.timeout, streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                return
            }

            let length = min(mtu, attempt.data.count - attempt.offset)
            guard length > 0 else {
                finish(attempt, .success(()))
                return
            }
            let bytes = attempt.data.subdata(in: attempt.offset..<(attempt.offset + length))
            if attempt.firstFragmentAt == nil {
                attempt.firstFragmentAt = scheduler.now
            }
            attempt.outstandingLength = length
            attempt.hasOutstandingFragment = true
            attempt.inlineCompletion = nil
            attempt.submissionInProgress = true
            let status = submitFragment(bytes) { [weak self, weak attempt] status in
                guard let self, let attempt else { return }
                if attempt.submissionInProgress {
                    attempt.inlineCompletion = status
                } else {
                    self.fragmentCompleted(attempt, status: status)
                }
            }
            attempt.submissionInProgress = false

            if let inlineStatus = attempt.inlineCompletion {
                attempt.inlineCompletion = nil
                if status == kIOReturnSuccess {
                    attempt.acceptedFragments += 1
                    if !applyCompletion(attempt, status: inlineStatus) { return }
                    continue
                }
                // A completion for a fragment the submit call says it did not accept violates
                // the fragment contract. Do not trust it; report the immediate failure.
                attempt.hasOutstandingFragment = false
                attempt.outstandingLength = 0
                fail(.channel(status), streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                return
            }

            guard status == kIOReturnSuccess else {
                // The fragment never reached IOBluetooth, so no bytes of it are on the wire.
                attempt.hasOutstandingFragment = false
                attempt.outstandingLength = 0
                fail(.channel(status), streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                return
            }
            attempt.acceptedFragments += 1
            // Deferred completion: `fragmentCompleted` resumes the pump.
            return
        }
    }

    private func fragmentCompleted(_ attempt: Attempt, status: IOReturn) {
        guard !attempt.finished, self.attempt === attempt, attempt.hasOutstandingFragment else {
            // A late callback from a fragment whose write already timed out, failed or was
            // aborted. It must not complete anything a second time.
            return
        }
        guard applyCompletion(attempt, status: status) else { return }
        pump(attempt)
    }

    /// Applies a fragment completion and returns whether another fragment should be submitted.
    private func applyCompletion(_ attempt: Attempt, status: IOReturn) -> Bool {
        attempt.hasOutstandingFragment = false
        let length = attempt.outstandingLength
        attempt.outstandingLength = 0

        guard status == kIOReturnSuccess else {
            fail(.channel(status), streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
            return false
        }
        // The one-shot timer only wakes the owner loop. The monotonic deadline is authoritative:
        // a final callback served after it must fail the command, even when the timer has not run
        // yet. At this point at least this fragment was accepted, so the stream is not reusable.
        if scheduler.now >= attempt.deadline {
            fail(.timeout, streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
            return false
        }
        attempt.offset += length
        if attempt.offset >= attempt.data.count {
            finish(attempt, .success(()))
            return false
        }
        return true
    }

    private func deadlineReached(_ attempt: Attempt) {
        guard !attempt.finished, self.attempt === attempt else { return }
        fail(.timeout, streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
    }

    private func fail(_ error: RFCOMMWriteFailure.Reason, streamUsable: Bool, attempt: Attempt) {
        if !streamUsable {
            // A prefix of this command may already be on the stream. Do not let a later write
            // produce a frame that starts in the middle of this one.
            poisoned = true
        }
        finish(
            attempt,
            .failure(RFCOMMWriteFailure(error: error, streamUsable: streamUsable))
        )
    }

    private func finish(_ attempt: Attempt, _ result: Result<Void, RFCOMMWriteFailure>) {
        guard !attempt.finished else { return }
        attempt.finished = true
        attempt.timer?.cancel()
        attempt.timer = nil
        if self.attempt === attempt {
            self.attempt = nil
        }
        let ended = scheduler.now
        let started = attempt.firstFragmentAt ?? ended
        lastStatistics = RFCOMMWriteStatistics(
            fragmentDuration: max(0, ended - started),
            fragments: attempt.acceptedFragments
        )
        attempt.completion(result)
    }

    private final class Attempt {
        let data: Data
        let deadline: TimeInterval
        let completion: (Result<Void, RFCOMMWriteFailure>) -> Void
        var timer: RFCOMMWriteDeadline?
        var offset = 0
        var outstandingLength = 0
        /// Monotonic time of the first fragment submission, for the opt-in statistics.
        var firstFragmentAt: TimeInterval?
        var hasOutstandingFragment = false
        /// Fragments for which `submitFragment` returned success. They may already be on the
        /// stream, so any later failure poisons it.
        var acceptedFragments = 0
        var pumping = false
        var submissionInProgress = false
        var inlineCompletion: IOReturn?
        var finished = false

        init(
            data: Data,
            deadline: TimeInterval,
            completion: @escaping (Result<Void, RFCOMMWriteFailure>) -> Void
        ) {
            self.data = data
            self.deadline = deadline
            self.completion = completion
        }
    }
}

/// Why a queued write failed, and whether the RFCOMM stream can still carry a fresh command.
public struct RFCOMMWriteFailure: Error, Equatable {
    public enum Reason: Equatable {
        case timeout
        case closed
        case busy
        case channel(IOReturn)
    }

    public let error: Reason
    /// True only when no fragment of the failed write reached IOBluetooth.
    public let streamUsable: Bool

    public init(error: Reason, streamUsable: Bool) {
        self.error = error
        self.streamUsable = streamUsable
    }
}

/// One-shot wake-up used for a write's whole deadline.
public protocol RFCOMMWriteDeadline: AnyObject {
    func cancel()
}

/// Monotonic clock plus a one-shot timer on the owner run loop.
public protocol RFCOMMWriteScheduler: AnyObject {
    var now: TimeInterval { get }
    func schedule(after interval: TimeInterval, _ body: @escaping () -> Void) -> RFCOMMWriteDeadline
}

/// Production scheduler: `ProcessInfo.systemUptime` and a non-repeating `Timer` on the current
/// run loop. The timer is only a wake-up; every state transition rechecks the monotonic deadline.
public final class RunLoopRFCOMMWriteScheduler: RFCOMMWriteScheduler {
    public init() {}

    public var now: TimeInterval {
        ProcessInfo.processInfo.systemUptime
    }

    public func schedule(after interval: TimeInterval, _ body: @escaping () -> Void) -> RFCOMMWriteDeadline {
        let timer = Timer(timeInterval: max(0, interval), repeats: false) { _ in body() }
        RunLoop.current.add(timer, forMode: .common)
        return TimerDeadline(timer: timer)
    }

    private final class TimerDeadline: RFCOMMWriteDeadline {
        private let timer: Timer

        init(timer: Timer) {
            self.timer = timer
        }

        func cancel() {
            timer.invalidate()
        }
    }
}

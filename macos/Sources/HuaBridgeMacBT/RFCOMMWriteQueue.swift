import Foundation
import IOBluetooth

/// Fragment count and RFCOMM window for one finished write.
///
/// Optional diagnostics: the helper attaches these to a successful `write` result only when
/// `HUABRIDGE_UPLOAD_TIMING=1` is set. They are durations and counts, never bytes or names.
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

/// How many RFCOMM fragments one write keeps in flight, and the environment switch that sets it.
///
/// One is the shipped default and exactly the old behaviour: a fragment is submitted only after
/// the previous completion. Two to four overlap the submissions so IOBluetooth can drain its own
/// queue without the helper waiting for each callback; ordering, the single deadline and the
/// poison-on-failure rules do not change. The value is read once per opened session from
/// `HUABRIDGE_HELPER_WRITE_WINDOW`; anything unset, non-numeric or out of range stays at 1.
public enum RFCOMMWriteWindow {
    /// Environment variable read by the helper when it opens a session.
    public static let environmentVariable = "HUABRIDGE_HELPER_WRITE_WINDOW"
    /// Shipped default: one fragment at a time.
    public static let `default` = 1
    /// Largest window the queue accepts.
    public static let maximum = 4

    /// Resolves the raw environment value to a window in `1...maximum`.
    public static func resolved(_ raw: String?) -> Int {
        guard let raw, let value = Int(raw.trimmingCharacters(in: .whitespaces)) else {
            return `default`
        }
        return min(maximum, max(1, value))
    }
}

/// One write split into negotiated-MTU fragments, advanced by IOBluetooth write callbacks.
///
/// The helper's steady state used to split and wait for every fragment inside
/// `HuaweiBluetoothSession.write(_:until:)` (a nested run loop per fragment). This queue keeps the
/// same splitting and one deadline for the whole write, submits up to `window` fragments at a
/// time (default one) and never polls: a fragment completion, the deadline timer or an abort
/// advances it.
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
    private let window: Int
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
        window: Int = RFCOMMWriteWindow.default,
        submitFragment: @escaping SubmitFragment
    ) {
        self.mtu = mtu
        self.scheduler = scheduler
        self.window = min(RFCOMMWriteWindow.maximum, max(1, window))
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
    /// Up to `window` fragments may be outstanding. They are submitted in byte order and their
    /// completions are consumed in submission order, so the queue's own accounting never advances
    /// past a fragment whose prefix is not known to be on the stream. `submitFragment` may call
    /// its completion inline (the tests exercise that, and the contract does not forbid it), so an
    /// inline completion is recorded while the submit call is on the stack and consumed below.
    /// Each loop iteration submits at most one fragment; a deferred completion is handled by
    /// `fragmentCompleted` and re-enters here after the callback returns. Fragment count therefore
    /// does not grow the stack.
    private func pump(_ attempt: Attempt) {
        guard !attempt.pumping else { return }
        attempt.pumping = true
        defer { attempt.pumping = false }

        while !attempt.finished, self.attempt === attempt {
            if !advanceCompleted(attempt) { return }
            if attempt.outstanding.count >= window { return }
            if scheduler.now >= attempt.deadline {
                fail(.timeout, streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                return
            }
            // Everything is submitted; the outstanding completions finish the command.
            guard attempt.nextOffset < attempt.data.count else { return }

            let length = min(mtu, attempt.data.count - attempt.nextOffset)
            let bytes = attempt.data.subdata(in: attempt.nextOffset..<(attempt.nextOffset + length))
            if attempt.firstFragmentAt == nil {
                attempt.firstFragmentAt = scheduler.now
            }
            let fragment = Fragment(length: length)
            attempt.submittingFragment = fragment
            attempt.inlineStatus = nil
            attempt.submissionInProgress = true
            let status = submitFragment(bytes) { [weak self, weak attempt] status in
                guard let self, let attempt else { return }
                // IOBluetooth accepted the fragment and completed it before the submit call
                // returned: record it for the loop instead of recursing.
                if attempt.submissionInProgress, attempt.submittingFragment === fragment {
                    attempt.inlineStatus = status
                } else {
                    fragment.status = status
                    self.fragmentCompleted(attempt)
                }
            }
            attempt.submissionInProgress = false
            attempt.submittingFragment = nil

            if status == kIOReturnNoResources {
                // Backpressure: IOBluetooth has no room for another fragment right now. No byte
                // of this fragment is on the stream, so it is not counted and its offset is not
                // consumed; the next completion re-enters the pump and retries it in order.
                if attempt.outstanding.isEmpty {
                    // Nothing can deliver the completion that would wake the retry.
                    fail(.channel(status), streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                    return
                }
                return
            }
            guard status == kIOReturnSuccess else {
                // The fragment never reached IOBluetooth, so no bytes of it are on the wire.
                fail(.channel(status), streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                return
            }

            attempt.nextOffset += length
            attempt.acceptedFragments += 1
            if let inlineStatus = attempt.inlineStatus {
                attempt.inlineStatus = nil
                fragment.status = inlineStatus
            }
            attempt.outstanding.append(fragment)
            // Loop: consume an inline completion, or submit more while the window has room.
        }
    }

    /// Consumes completed fragments in submission order; returns whether the pump may continue.
    ///
    /// A completion out of order is kept on its fragment and only consumed once every earlier
    /// fragment completed, so a window never changes the byte accounting.
    private func advanceCompleted(_ attempt: Attempt) -> Bool {
        while let first = attempt.outstanding.first, let status = first.status {
            attempt.outstanding.removeFirst()
            guard status == kIOReturnSuccess else {
                fail(.channel(status), streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                return false
            }
            // The one-shot timer only wakes the owner loop. The monotonic deadline is
            // authoritative: a final callback served after it must fail the command, even when the
            // timer has not run yet.
            if scheduler.now >= attempt.deadline {
                fail(.timeout, streamUsable: attempt.acceptedFragments == 0, attempt: attempt)
                return false
            }
            attempt.completedOffset += first.length
            if attempt.completedOffset >= attempt.data.count {
                finish(attempt, .success(()))
                return false
            }
        }
        return true
    }

    private func fragmentCompleted(_ attempt: Attempt) {
        guard !attempt.finished, self.attempt === attempt else {
            // A late callback from a fragment whose write already timed out, failed or was
            // aborted. It must not complete anything a second time.
            return
        }
        // `fragmentCompleted` is also reached from a completion that fires while a submit call is
        // on the stack. The status is already recorded on its fragment; the pumping guard makes
        // this a no-op and the active loop consumes it.
        pump(attempt)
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

    /// One accepted fragment, in submission order.
    private final class Fragment {
        /// Bytes this fragment carries; used for in-order accounting.
        let length: Int
        /// Set once IOBluetooth called the completion; nil while outstanding.
        var status: IOReturn?

        init(length: Int) {
            self.length = length
        }
    }

    private final class Attempt {
        let data: Data
        let deadline: TimeInterval
        let completion: (Result<Void, RFCOMMWriteFailure>) -> Void
        var timer: RFCOMMWriteDeadline?
        /// Next byte to submit.
        var nextOffset = 0
        /// Bytes of the prefix whose fragments all completed.
        var completedOffset = 0
        /// Submitted fragments awaiting completion, in submission order.
        var outstanding: [Fragment] = []
        /// Monotonic time of the first fragment submission, for the opt-in statistics.
        var firstFragmentAt: TimeInterval?
        /// Fragments for which `submitFragment` returned success. They may already be on the
        /// stream, so any later failure poisons it.
        var acceptedFragments = 0
        var pumping = false
        /// Set only while `submitFragment` is on the stack, so an inline completion is not
        /// mistaken for a deferred one.
        var submissionInProgress = false
        var submittingFragment: Fragment?
        var inlineStatus: IOReturn?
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

import Foundation
import IOBluetooth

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
    /// `completion` must be called exactly once after IOBluetooth no longer uses the buffer.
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
        submitNextFragment(attempt)
    }

    /// Aborts the current write (if any) and refuses later ones. Used by `close()`.
    public func abort() {
        closed = true
        if let attempt {
            finish(attempt, .failure(RFCOMMWriteFailure(error: .closed, streamUsable: false)))
        }
    }

    // MARK: - State machine

    private func submitNextFragment(_ attempt: Attempt) {
        guard !attempt.finished, self.attempt === attempt, !attempt.hasOutstandingFragment else {
            return
        }
        if scheduler.now >= attempt.deadline {
            fail(.timeout, streamUsable: attempt.fragmentsQueued == 0, attempt: attempt)
            return
        }

        let length = min(mtu, attempt.data.count - attempt.offset)
        guard length > 0 else {
            finish(attempt, .success(()))
            return
        }
        let bytes = attempt.data.subdata(in: attempt.offset..<(attempt.offset + length))
        attempt.outstandingLength = length
        attempt.hasOutstandingFragment = true
        let queuedBefore = attempt.fragmentsQueued
        let status = submitFragment(bytes) { [weak self, weak attempt] status in
            guard let self, let attempt else { return }
            self.fragmentCompleted(attempt, status: status)
        }

        guard !attempt.finished else { return }
        guard status == kIOReturnSuccess else {
            // The fragment never reached IOBluetooth, so no bytes of it are on the wire.
            attempt.hasOutstandingFragment = false
            attempt.outstandingLength = 0
            fail(.channel(status), streamUsable: queuedBefore == 0, attempt: attempt)
            return
        }
        attempt.fragmentsQueued += 1
    }

    private func fragmentCompleted(_ attempt: Attempt, status: IOReturn) {
        guard !attempt.finished, self.attempt === attempt, attempt.hasOutstandingFragment else {
            // A late callback from a fragment whose write already timed out, failed or was
            // aborted. It must not complete anything a second time.
            return
        }
        attempt.hasOutstandingFragment = false
        let length = attempt.outstandingLength
        attempt.outstandingLength = 0

        guard status == kIOReturnSuccess else {
            fail(.channel(status), streamUsable: attempt.fragmentsQueued == 0, attempt: attempt)
            return
        }
        attempt.offset += length
        if attempt.offset >= attempt.data.count {
            finish(attempt, .success(()))
        } else {
            submitNextFragment(attempt)
        }
    }

    private func deadlineReached(_ attempt: Attempt) {
        guard !attempt.finished, self.attempt === attempt else { return }
        fail(.timeout, streamUsable: attempt.fragmentsQueued == 0, attempt: attempt)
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
        attempt.completion(result)
    }

    private final class Attempt {
        let data: Data
        let deadline: TimeInterval
        let completion: (Result<Void, RFCOMMWriteFailure>) -> Void
        var timer: RFCOMMWriteDeadline?
        var offset = 0
        var outstandingLength = 0
        var hasOutstandingFragment = false
        var fragmentsQueued = 0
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

import CoreFoundation
import Foundation

/// FIFO of stdin lines with one wake-up signal, shared by the reader thread and the owner run loop.
///
/// `drain()` copies the pending lines and clears them under the lock, then returns; line handling
/// happens with no mailbox lock held. A push while the owner is dispatching leaves either
/// `hasPending` true or a signalled run-loop source, so the wake-up cannot be lost.
final class StdinMailbox {
    private let lock = NSLock()
    private var lines: [String] = []
    private var finished = false
    private var wake: () -> Void

    init(wake: @escaping () -> Void = {}) {
        self.wake = wake
    }

    func setWakeHandler(_ wake: @escaping () -> Void) {
        lock.lock()
        self.wake = wake
        lock.unlock()
    }

    func push(_ line: String) {
        lock.lock()
        lines.append(line)
        lock.unlock()
        signal()
    }

    func finish() {
        lock.lock()
        finished = true
        lock.unlock()
        signal()
    }

    func drain() -> (lines: [String], finished: Bool) {
        lock.lock()
        let pending = lines
        lines.removeAll(keepingCapacity: true)
        let finished = self.finished
        lock.unlock()
        return (pending, finished)
    }

    func hasPending() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return !lines.isEmpty || finished
    }

    private func signal() {
        lock.lock()
        let wake = self.wake
        lock.unlock()
        wake()
    }
}

/// A persistent run-loop source whose only job is to make a blocked `RunLoop.run` return.
///
/// `CFRunLoopSourceSignal` plus `CFRunLoopWakeUp` are thread-safe. Unlike a bare wake-up, the
/// signal stays pending on the source until the run loop services it, so a push between the
/// owner's last `hasPending` check and `RunLoop.run` cannot be lost.
final class RunLoopWakeSource {
    private let lock = NSLock()
    private var source: CFRunLoopSource?
    private var runLoop: CFRunLoop?

    func install(on runLoop: RunLoop = .current) {
        var context = CFRunLoopSourceContext(
            version: 0,
            info: Unmanaged.passUnretained(self).toOpaque(),
            retain: nil,
            release: nil,
            copyDescription: nil,
            equal: nil,
            hash: nil,
            schedule: nil,
            cancel: nil,
            perform: { info in
                guard let info else { return }
                // The source exists only to wake the loop; the owner drains afterwards.
                _ = Unmanaged<RunLoopWakeSource>.fromOpaque(info).takeUnretainedValue()
            }
        )
        guard let source = CFRunLoopSourceCreate(kCFAllocatorDefault, 0, &context) else { return }
        CFRunLoopAddSource(runLoop.getCFRunLoop(), source, .commonModes)

        lock.lock()
        self.source = source
        self.runLoop = runLoop.getCFRunLoop()
        lock.unlock()
    }

    func signal() {
        lock.lock()
        let source = self.source
        let runLoop = self.runLoop
        lock.unlock()
        guard let source, let runLoop else { return }
        CFRunLoopSourceSignal(source)
        CFRunLoopWakeUp(runLoop)
    }
}

/// Blocking owner-thread loop: drain stdin, handle it, then wait for the next wake.
///
/// Discoveries and `open` still run their own bounded nested run loops. The wake source may fire
/// during those, but its perform callback only returns; dispatch stays in this outer loop, so a
/// request queued during an open is handled in FIFO order once `open` returns and never reenters
/// the engine.
final class HelperMainLoop {
    let mailbox: StdinMailbox
    private let source = RunLoopWakeSource()
    private let onLines: ([String]) -> Void
    private let onEOF: () -> Void

    init(
        mailbox: StdinMailbox,
        onLines: @escaping ([String]) -> Void,
        onEOF: @escaping () -> Void
    ) {
        self.mailbox = mailbox
        self.onLines = onLines
        self.onEOF = onEOF
        let wakeSource = source
        mailbox.setWakeHandler { [weak wakeSource] in wakeSource?.signal() }
    }

    /// Must run on the thread that will call `run`.
    func install() {
        source.install(on: .current)
    }

    /// Runs until stdin EOF or a caller-supplied stop, then returns the process status.
    func run() -> Int32 {
        while true {
            let pending = mailbox.drain()
            if !pending.lines.isEmpty {
                onLines(pending.lines)
            }
            if pending.finished {
                onEOF()
                return 0
            }
            if mailbox.hasPending() {
                continue
            }
            // No timeout: the wake source, an IOBluetooth callback or a write deadline timer
            // returns this. There is no idle polling.
            RunLoop.current.run(mode: .default, before: .distantFuture)
        }
    }
}

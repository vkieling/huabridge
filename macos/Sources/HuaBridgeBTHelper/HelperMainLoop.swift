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

/// A bounded stdin reader: one UTF-8 line at a time, never buffering past a fixed ceiling.
///
/// `readLine` has no length limit, so a client could make the helper allocate until it is killed.
/// This reader buffers at most `limit` bytes of a line; a longer line is discarded through its
/// newline and returned as an empty string, which the engine answers with `bad_request` like any
/// other malformed request. The partial line never reaches the parser.
final class CappedLineReader {
    private static let newline: UInt8 = 0x0A
    private static let chunkSize = 64 * 1024

    private let handle: FileHandle
    private let limit: Int
    private var pending = Data()
    private var atEOF = false
    private var discarding = false

    init(handle: FileHandle = .standardInput, limit: Int = HelperProtocol.maximumRequestLineBytes) {
        self.handle = handle
        self.limit = limit
    }

    /// The next line without its newline, or `nil` at EOF.
    func nextLine() -> String? {
        while true {
            if let newline = pending.firstIndex(of: Self.newline) {
                let line = pending[pending.startIndex..<newline]
                let tooLong = line.count > limit
                let remainder = pending[pending.index(after: newline)...]
                pending = Data(remainder)
                if tooLong || discarding {
                    discarding = false
                    return ""
                }
                return String(decoding: line, as: UTF8.self)
            }

            if atEOF {
                if discarding {
                    discarding = false
                    return ""
                }
                if pending.isEmpty { return nil }
                let line = String(decoding: pending, as: UTF8.self)
                pending.removeAll(keepingCapacity: true)
                return line
            }

            if pending.count > limit {
                // Stop keeping the rest of this line; the newline still has to be consumed.
                pending.removeAll(keepingCapacity: true)
                discarding = true
            }

            // `FileHandle.read(upToCount:)` waits for the full count or EOF on a pipe, so one short
            // request would sit unread until the client gave up. `read(2)` returns what is there.
            let chunk = readAvailable()
            guard let chunk, !chunk.isEmpty else {
                atEOF = true
                continue
            }

            if discarding {
                if let newline = chunk.firstIndex(of: Self.newline) {
                    discarding = false
                    pending.append(chunk[chunk.index(after: newline)...])
                }
            } else {
                pending.append(chunk)
            }
        }
    }

    /// Blocks until at least one byte is readable and returns up to `chunkSize` bytes; empty at
    /// EOF, `nil` on a read error.
    private func readAvailable() -> Data? {
        var buffer = [UInt8](repeating: 0, count: Self.chunkSize)
        while true {
            let count = buffer.withUnsafeMutableBytes { raw in
                Darwin.read(handle.fileDescriptor, raw.baseAddress, raw.count)
            }
            if count >= 0 { return Data(buffer[0..<count]) }
            if errno != EINTR { return nil }
        }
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

    /// Installs once. Returns false if the source could not be created; callers must not block in
    /// a run loop that has no wake source.
    @discardableResult
    func install(on runLoop: RunLoop = .current) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard source == nil else { return true }

        // The perform callback has no work: signal + wake makes the blocked loop return, and the
        // owner drains the mailbox afterwards. With no captured `self`, the source holds no
        // unretained pointer and needs no retain/release callbacks.
        var context = CFRunLoopSourceContext(
            version: 0,
            info: nil,
            retain: nil,
            release: nil,
            copyDescription: nil,
            equal: nil,
            hash: nil,
            schedule: nil,
            cancel: nil,
            perform: { _ in }
        )
        guard let source = CFRunLoopSourceCreate(kCFAllocatorDefault, 0, &context) else {
            return false
        }
        CFRunLoopAddSource(runLoop.getCFRunLoop(), source, .commonModes)
        self.source = source
        self.runLoop = runLoop.getCFRunLoop()
        return true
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
    private var installed = false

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

    /// Must run on the thread that will call `run`. Returns false when the wake source could not
    /// be created; the loop must not block in that case.
    @discardableResult
    func install() -> Bool {
        installed = source.install(on: .current)
        return installed
    }

    /// Runs until stdin EOF, then returns the process status. 1 means the wake source was never
    /// installed, so no request can be woken and nothing is processed.
    func run() -> Int32 {
        guard installed else { return 1 }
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

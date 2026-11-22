import Foundation

/// `huawei-bt-helper`: the NDJSON Bluetooth Classic helper (`docs/helper-protocol.md`).
///
/// The main thread owns the run loop (IOBluetooth callbacks need it): it drains request lines a
/// background thread read from stdin, then pumps the open channel for at most 50 ms. stdout
/// carries protocol lines only; this process writes nothing to stderr.
@main
struct HuaweiBTHelperMain {
    static func main() {
        let queue = RequestQueue()
        let output = FileHandle.standardOutput
        let engine = HelperEngine(
            backend: IOBluetoothBackend(),
            emit: { event in
                let line = HelperProtocol.encodeLine(event) + "\n"
                output.write(Data(line.utf8))
            }
        )

        engine.sendHello()

        let reader = Thread {
            while true {
                guard let line = readLine(strippingNewline: true) else {
                    queue.finish()
                    return
                }
                queue.push(line)
            }
        }
        reader.start()

        while true {
            let pending = queue.drain()
            for line in pending.lines {
                engine.handle(line: line)
            }
            if pending.finished {
                engine.shutdown()
                exit(0)
            }
            if engine.isOpen {
                engine.pump()
            } else {
                _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.02))
            }
        }
    }
}

/// Lines read on the stdin thread, handed to the main thread under a lock.
final class RequestQueue {
    private let lock = NSLock()
    private var lines: [String] = []
    private var finished = false

    func push(_ line: String) {
        lock.lock()
        lines.append(line)
        lock.unlock()
    }

    func finish() {
        lock.lock()
        finished = true
        lock.unlock()
    }

    func drain() -> (lines: [String], finished: Bool) {
        lock.lock()
        defer { lock.unlock() }
        let pending = lines
        lines.removeAll(keepingCapacity: true)
        return (pending, finished)
    }
}

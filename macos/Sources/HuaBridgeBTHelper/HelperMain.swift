import Foundation

/// `huabridge-bt-helper`: the NDJSON Bluetooth Classic helper (`docs/helper-protocol.md`).
///
/// The main thread owns the run loop (IOBluetooth callbacks need it). A background thread reads
/// stdin lines into a FIFO mailbox and wakes the main run loop through a persistent source; the
/// main thread handles each line in order and never polls the radio. stdout carries protocol lines
/// only; this process writes nothing to stderr.
@main
struct HuaBridgeBTHelperMain {
    static func main() {
        let output = FileHandle.standardOutput
        let engine = HelperEngine(
            backend: IOBluetoothBackend(),
            emit: { event in
                let line = HelperProtocol.encodeLine(event) + "\n"
                output.write(Data(line.utf8))
            }
        )
        let mailbox = StdinMailbox()
        let loop = HelperMainLoop(
            mailbox: mailbox,
            onLines: { lines in
                for line in lines {
                    engine.handle(line: line)
                }
            },
            onEOF: {
                engine.shutdown()
            }
        )

        guard loop.install() else {
            // Without a wake source the loop would block forever and never answer the client.
            exit(1)
        }
        // First protocol line, before the reader can hand over any request.
        engine.sendHello()

        let reader = Thread {
            let lines = CappedLineReader()
            while true {
                guard let line = lines.nextLine() else {
                    mailbox.finish()
                    return
                }
                mailbox.push(line)
            }
        }
        reader.start()

        exit(loop.run())
    }
}

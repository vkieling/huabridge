import Foundation

/// Request dispatch and connection state for `huawei-bt-helper`.
///
/// Owns no radio: every Bluetooth action goes through `BluetoothBackend`. The main loop calls
/// `handle(line:)` for each stdin line and `pump()` once per iteration to drain received bytes.
/// Contract: `docs/helper-protocol.md`.
final class HelperEngine {
    private let backend: BluetoothBackend
    private let emit: (HelperEvent) -> Void
    private let now: () -> TimeInterval
    private let readWindow: TimeInterval
    private let writeTimeout: TimeInterval

    private(set) var isOpen = false
    private(set) var eofReached = false

    init(
        backend: BluetoothBackend,
        emit: @escaping (HelperEvent) -> Void,
        now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
        readWindow: TimeInterval = 0.05,
        writeTimeout: TimeInterval = HelperProtocol.defaultWriteTimeout
    ) {
        self.backend = backend
        self.emit = emit
        self.now = now
        self.readWindow = readWindow
        self.writeTimeout = writeTimeout
    }

    /// The protocol's first event, emitted once before any request is read.
    func sendHello() {
        emit(.hello)
    }

    func handle(line: String) {
        switch HelperProtocol.parse(line: line) {
        case let .invalid(id, message):
            emit(.result(
                id: id,
                ok: false,
                payload: [:],
                failure: HelperFailure(code: .badRequest, message: message)
            ))
        case let .request(request):
            dispatch(request)
        }
    }

    /// Reads at most one chunk from the open channel and reports the outcome.
    func pump() {
        guard isOpen else { return }
        do {
            if let chunk = try backend.read(until: now() + readWindow) {
                emit(.data(chunk))
            }
        } catch HelperBackendError.closed {
            isOpen = false
            emit(.closed(reason: .remote))
        } catch {
            isOpen = false
            let failure = failure(for: error)
            emit(.error(failure.code))
            emit(.closed(reason: .error))
        }
    }

    /// stdin EOF: close the channel and let the caller exit 0. No event is written, because the
    /// client's stdin is already gone; the process exit is the signal.
    func shutdown() {
        if isOpen {
            backend.close()
            isOpen = false
        }
        eofReached = true
    }

    private func dispatch(_ request: HelperRequest) {
        switch request.kind {
        case let .diagnose(address):
            succeed(request.id, payload: ["diagnosis": backend.diagnose(address: address)])

        case .pairedDevices:
            run(request.id) {
                ["devices": try backend.pairedDevices().map(\.json)]
            }

        case let .scan(timeout):
            run(request.id) {
                ["devices": try backend.scan(timeout: timeout).map(\.json)]
            }

        case let .services(address, timeout):
            run(request.id) {
                ["services": try backend.services(address: address, timeout: timeout).map(\.json)]
            }

        case let .open(address, serviceUUIDBytes, channel, timeout):
            guard !isOpen else {
                fail(request.id, .busy)
                return
            }
            do {
                let mtu = try backend.open(
                    address: address,
                    serviceUUIDBytes: serviceUUIDBytes,
                    channel: channel,
                    timeout: timeout
                )
                isOpen = true
                succeed(request.id, payload: ["mtu": mtu])
            } catch {
                // An open that failed (a deadline in particular) may still have connected the
                // channel. Close it now so the process does not hold RFCOMM for a session the host
                // has given up on; a late IOBluetooth callback closes its own channel as well
                // (`HuaweiBluetoothSession.rfcommChannelOpenComplete`).
                if backend.isOpen { backend.close() }
                isOpen = false
                fail(request.id, failure(for: error))
            }

        case let .write(data):
            guard isOpen else {
                fail(request.id, .notOpen)
                return
            }
            do {
                try backend.write(data, timeout: writeTimeout)
                succeed(request.id)
            } catch {
                fail(request.id, failure(for: error))
                if !backend.isOpen {
                    isOpen = false
                    emit(.closed(reason: .remote))
                }
            }

        case .close:
            if isOpen {
                backend.close()
                isOpen = false
            }
            succeed(request.id)
            emit(.closed(reason: .local))
        }
    }

    private func run(_ id: Int, _ body: () throws -> [String: Any]) {
        do {
            succeed(id, payload: try body())
        } catch {
            fail(id, failure(for: error))
        }
    }

    private func succeed(_ id: Int, payload: [String: Any] = [:]) {
        emit(.result(id: id, ok: true, payload: payload, failure: nil))
    }

    private func fail(_ id: Int, _ error: HelperBackendError) {
        fail(id, HelperFailure(code: error.code, message: error.message))
    }

    private func fail(_ id: Int, _ failure: HelperFailure) {
        emit(.result(id: id, ok: false, payload: [:], failure: failure))
    }

    private func failure(for error: Error) -> HelperFailure {
        let backendError = (error as? HelperBackendError) ?? .io
        return HelperFailure(code: backendError.code, message: backendError.message)
    }
}

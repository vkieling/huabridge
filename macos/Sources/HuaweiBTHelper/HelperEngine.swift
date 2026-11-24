import Foundation

/// Request dispatch and connection state for `huawei-bt-helper`.
///
/// Owns no radio: every Bluetooth action goes through `BluetoothBackend`. The main run loop calls
/// `handle(line:)` for each stdin line; the backend calls back with data, write completion and
/// close events on that same thread. There is no pump and no periodic poll.
/// Contract: `docs/helper-protocol.md`.
final class HelperEngine {
    private struct PendingWrite {
        let id: Int
        let data: Data
        let deadline: TimeInterval
    }

    private let backend: BluetoothBackend
    private let emit: (HelperEvent) -> Void
    private let now: () -> TimeInterval
    private let writeTimeout: TimeInterval

    private(set) var isOpen = false
    private(set) var eofReached = false
    private var pendingWrites: [PendingWrite] = []
    private var activeWriteID: Int?
    /// Distinguishes a live write from a stale backend completion that happens to carry the same
    /// request id (for example a late callback after close and a new open).
    private var writeToken: UInt64 = 0
    private var activeWriteToken: UInt64?
    /// `advanceWrites` re-enters when a backend completes a write synchronously (empty payload,
    /// immediate queue failure, deadline already passed). The guard turns that into a single
    /// iterative drain instead of recursion proportional to the queued request count.
    private var advancingWrites = false

    init(
        backend: BluetoothBackend,
        emit: @escaping (HelperEvent) -> Void,
        now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
        writeTimeout: TimeInterval = HelperProtocol.defaultWriteTimeout
    ) {
        self.backend = backend
        self.emit = emit
        self.now = now
        self.writeTimeout = writeTimeout
        backend.onData = { [weak self] data in
            self?.received(data)
        }
        backend.onClosed = { [weak self] reason in
            self?.backendClosed(reason)
        }
    }

    /// The protocol's first event, emitted once before any request is read.
    func sendHello() {
        emit(.hello)
    }

    func handle(line: String) {
        guard !eofReached else { return }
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

    /// stdin EOF: close the channel and let the caller exit 0. No event is written, because the
    /// client's stdin is already gone; the process exit is the signal.
    ///
    /// `eofReached` is set before the close so a write that is aborted during `backend.close()`
    /// cannot produce a result after shutdown.
    func shutdown() {
        guard !eofReached else { return }
        eofReached = true
        activeWriteID = nil
        activeWriteToken = nil
        pendingWrites.removeAll(keepingCapacity: false)
        if isOpen {
            isOpen = false
            backend.close()
        }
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
                // Only now: data that arrived during the open may be flushed, after the result.
                backend.startStreaming()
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
            pendingWrites.append(PendingWrite(
                id: request.id,
                data: data,
                deadline: now() + writeTimeout
            ))
            advanceWrites()

        case .close:
            if isOpen {
                // Aborts an in-flight write first; its result is emitted before the close result.
                isOpen = false
                backend.close()
            }
            if let activeWriteID {
                // A backend that did not answer the abort must still give the accepted write one
                // result before the close result.
                self.activeWriteID = nil
                activeWriteToken = nil
                fail(activeWriteID, .closed)
            }
            failPendingWrites(.notOpen)
            succeed(request.id)
            emit(.closed(reason: .local))
        }
    }

    // MARK: - Receive and close callbacks

    private func received(_ data: Data) {
        guard !eofReached, isOpen else { return }
        emit(.data(data))
    }

    private func backendClosed(_ close: HelperBackendClose) {
        guard !eofReached, isOpen else { return }
        isOpen = false
        // A backend aborts its write queue before reporting a close; this is the defensive path
        // that still gives an accepted write exactly one result.
        if let activeWriteID {
            self.activeWriteID = nil
            activeWriteToken = nil
            fail(activeWriteID, .closed)
        }
        failPendingWrites(.notOpen)
        switch close {
        case .remote:
            emit(.closed(reason: .remote))
        case .error(let code):
            emit(.error(code))
            emit(.closed(reason: .error))
        case .writeFailure:
            emit(.closed(reason: .error))
        }
    }

    // MARK: - Writes

    /// Drains queued writes iteratively.
    ///
    /// A backend may complete synchronously: an empty command and an immediate queue failure do
    /// so, and an expired queued request is answered without reaching the backend at all. When
    /// that happens `completedWrite` only clears the active slot; this loop then continues with
    /// the next queued request. The stack stays constant regardless of how many requests are
    /// queued, and `advancingWrites` makes a nested call a no-op. If the channel stopped being
    /// usable, this returns and `backendClosed`/`close` answer the remaining requests.
    private func advanceWrites() {
        guard !advancingWrites else { return }
        advancingWrites = true
        defer { advancingWrites = false }

        while !eofReached, isOpen, backend.isOpen, activeWriteID == nil, !pendingWrites.isEmpty {
            let write = pendingWrites.removeFirst()
            // The deadline starts when the request is accepted, not when a queued write is
            // submitted.
            guard now() < write.deadline else {
                fail(write.id, .timeout)
                continue
            }
            writeToken += 1
            let token = writeToken
            activeWriteID = write.id
            activeWriteToken = token
            backend.write(write.data, timeout: max(0, write.deadline - now())) { [weak self] result in
                self?.completedWrite(token: token, id: write.id, result: result)
            }
            if activeWriteID != nil {
                // Deferred completion; `completedWrite` resumes the drain.
                return
            }
            // Synchronous completion already answered this request; take the next one.
        }
    }

    private func completedWrite(token: UInt64, id: Int, result: Result<Void, HelperBackendError>) {
        guard !eofReached else {
            if activeWriteToken == token {
                activeWriteID = nil
                activeWriteToken = nil
            }
            return
        }
        guard activeWriteToken == token, activeWriteID == id else { return }
        activeWriteID = nil
        activeWriteToken = nil
        switch result {
        case .success:
            succeed(id)
        case .failure(let error):
            fail(id, error)
        }
        // A backend that closed the channel reports `onClosed` next; do not start a fragment on
        // a session that is already gone.
        if isOpen, backend.isOpen {
            advanceWrites()
        }
    }

    private func failPendingWrites(_ error: HelperBackendError) {
        let pending = pendingWrites
        pendingWrites.removeAll(keepingCapacity: false)
        for write in pending {
            fail(write.id, error)
        }
    }

    // MARK: - Results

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

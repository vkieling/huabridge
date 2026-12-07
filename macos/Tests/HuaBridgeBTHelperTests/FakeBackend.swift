import XCTest
@testable import HuaBridgeBTHelper

/// Offline backend: records calls, returns scripted results, never touches IOBluetooth.
final class FakeBackend: BluetoothBackend {
    struct OpenCall: Equatable {
        let address: String
        let serviceUUIDBytes: [UInt8]
        let channel: UInt8?
        let timeout: TimeInterval
    }

    private struct HeldWrite {
        let data: Data
        let timeout: TimeInterval
        let completion: (Result<Void, HelperBackendError>) -> Void
    }

    var isOpen = false
    var onData: ((Data) -> Void)?
    var onClosed: ((HelperBackendClose) -> Void)?
    /// Scripted statistics for the next successful write; `nil` models a backend that measured none.
    var nextWriteStatistics: HelperWriteStatistics?
    /// Statistics for the write whose completion is running now.
    private(set) var lastWriteStatistics: HelperWriteStatistics?
    var diagnosis: [String: Any] = ["bluetoothAuthorization": "allowedAlways"]
    var pairedResult: [HelperDevice] = []
    var scanResult: [HelperDevice] = []
    var servicesResult: [HelperService] = []
    /// `true` scripts "macOS already had it paired"; a failure models a failed bond.
    var bondResult: Result<Bool, HelperBackendError> = .success(true)
    var openResult: Result<Int, HelperBackendError> = .success(244)
    /// Simulates IOBluetooth completing an open after the backend already reported a failure.
    var openFailureLeavesChannelOpen = false
    /// Bytes delivered by `startStreaming`, after the engine has emitted the open result.
    var earlyData: [Data] = []
    /// A close that arrives while the open was still running.
    var earlyClose: HelperBackendClose?
    /// When true a write completion is held until the test calls `completeHeldWrite`.
    var holdsWrites = false
    var writeError: HelperBackendError?
    /// A scripted failure closes the channel before the completion runs, as a partial write does.
    var writeFailureClosesChannel = false

    private(set) var pairedCalls = 0
    private(set) var scanCalls: [TimeInterval] = []
    private(set) var servicesCalls: [(address: String, timeout: TimeInterval)] = []
    private(set) var bondCalls: [(address: String, timeout: TimeInterval)] = []
    private(set) var diagnoseCalls: [String] = []
    private(set) var openCalls: [OpenCall] = []
    private(set) var startStreamingCalls = 0
    private(set) var writes: [Data] = []
    private(set) var writeTimeouts: [TimeInterval] = []
    private(set) var closeCalls = 0
    private var heldWrite: HeldWrite?
    /// Completions that the backend abandoned on close. A real IOBluetooth write callback may
    /// still arrive after this, which is what the engine's token guards against.
    private(set) var abandonedCompletions: [(Result<Void, HelperBackendError>) -> Void] = []

    func diagnose(address: String) -> [String: Any] {
        diagnoseCalls.append(address)
        return diagnosis
    }

    func pairedDevices() throws -> [HelperDevice] {
        pairedCalls += 1
        return pairedResult
    }

    func scan(timeout: TimeInterval) throws -> [HelperDevice] {
        scanCalls.append(timeout)
        return scanResult
    }

    func services(address: String, timeout: TimeInterval) throws -> [HelperService] {
        servicesCalls.append((address, timeout))
        return servicesResult
    }

    func bond(address: String, timeout: TimeInterval) throws -> Bool {
        bondCalls.append((address, timeout))
        return try bondResult.get()
    }

    func open(address: String, serviceUUIDBytes: [UInt8], channel: UInt8?, timeout: TimeInterval) throws -> Int {
        openCalls.append(OpenCall(
            address: address,
            serviceUUIDBytes: serviceUUIDBytes,
            channel: channel,
            timeout: timeout
        ))
        switch openResult {
        case .success(let mtu):
            isOpen = true
            return mtu
        case .failure(let error):
            if openFailureLeavesChannelOpen { isOpen = true }
            throw error
        }
    }

    func startStreaming() {
        startStreamingCalls += 1
        guard isOpen else { return }
        for chunk in earlyData {
            onData?(chunk)
        }
        earlyData.removeAll()
        if let earlyClose {
            self.earlyClose = nil
            onClosed?(earlyClose)
        }
    }

    func write(_ data: Data, timeout: TimeInterval, completion: @escaping (Result<Void, HelperBackendError>) -> Void) {
        writes.append(data)
        writeTimeouts.append(timeout)
        lastWriteStatistics = nil
        // The real session answers an empty command synchronously, without a fragment.
        if data.isEmpty {
            lastWriteStatistics = HelperWriteStatistics(fragmentDuration: 0, fragments: 0)
            completion(.success(()))
            return
        }
        if let writeError {
            if writeFailureClosesChannel { isOpen = false }
            completion(.failure(writeError))
            return
        }
        if holdsWrites {
            lastWriteStatistics = nextWriteStatistics
            heldWrite = HeldWrite(data: data, timeout: timeout, completion: completion)
            return
        }
        lastWriteStatistics = nextWriteStatistics
        completion(.success(()))
    }

    func close() {
        closeCalls += 1
        isOpen = false
        if let held = heldWrite {
            heldWrite = nil
            held.completion(.failure(.closed))
            abandonedCompletions.append(held.completion)
        }
    }

    /// Replays a completion that a real write callback delivered after the channel was closed.
    func completeAbandonedWrite(_ result: Result<Void, HelperBackendError>) {
        guard !abandonedCompletions.isEmpty else {
            XCTFail("no abandoned completion")
            return
        }
        abandonedCompletions.removeFirst()(result)
    }

    /// Completes the write the test asked the backend to hold.
    func completeHeldWrite(_ result: Result<Void, HelperBackendError>) {
        guard let held = heldWrite else {
            XCTFail("no held write")
            return
        }
        heldWrite = nil
        held.completion(result)
    }

    /// Simulates the watch closing an open channel.
    func simulateRemoteClose() {
        guard isOpen else { return }
        isOpen = false
        if let held = heldWrite {
            heldWrite = nil
            held.completion(.failure(.closed))
        }
        onClosed?(.remote)
    }

    /// Simulates a receive failure or a partial-write failure closing the channel.
    func simulateFailureClose(_ close: HelperBackendClose) {
        guard isOpen else { return }
        isOpen = false
        if let held = heldWrite {
            heldWrite = nil
            held.completion(.failure(.closed))
        }
        onClosed?(close)
    }

    func receive(_ data: Data) {
        guard isOpen else { return }
        onData?(data)
    }
}

/// Fake backend plus a captured event stream.
final class Harness {
    let backend = FakeBackend()
    private(set) var events: [HelperEvent] = []
    var now: TimeInterval = 1_000
    private(set) var engine: HelperEngine!

    init(timingEnabled: Bool = false) {
        engine = HelperEngine(
            backend: backend,
            emit: { [weak self] event in self?.events.append(event) },
            now: { [weak self] in self?.now ?? 0 },
            writeTimeout: 3,
            timingEnabled: timingEnabled
        )
    }

    func send(_ line: String) {
        engine.handle(line: line)
    }

    func send(_ request: String, id: Int, fields: [String: Any] = [:]) {
        var object = fields
        object["id"] = id
        object["request"] = request
        let data = try! JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        engine.handle(line: String(decoding: data, as: UTF8.self))
    }

    /// Results for one id, in emission order.
    func results(_ id: Int) -> [HelperEvent] {
        events.filter {
            if case .result(id, _, _, _) = $0 { return true }
            return false
        }.filter {
            if case .result(let eventID, _, _, _) = $0 { return eventID == id }
            return false
        }
    }

    var lastResult: HelperEvent? {
        events.last {
            if case .result = $0 { return true }
            return false
        }
    }
}

func resultEvent(_ events: [HelperEvent], id: Int) -> (ok: Bool, payload: [String: Any], failure: HelperFailure?)? {
    for event in events {
        if case let .result(eventID, ok, payload, failure) = event, eventID == id {
            return (ok, payload, failure)
        }
    }
    return nil
}

func resultCount(_ events: [HelperEvent], id: Int) -> Int {
    events.filter {
        if case let .result(eventID, _, _, _) = $0 { return eventID == id }
        return false
    }.count
}

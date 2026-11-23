import XCTest
@testable import HuaweiBTHelper

/// Offline backend: records calls, returns scripted results, never touches IOBluetooth.
final class FakeBackend: BluetoothBackend {
    struct OpenCall: Equatable {
        let address: String
        let serviceUUIDBytes: [UInt8]
        let channel: UInt8?
        let timeout: TimeInterval
    }

    var isOpen = false
    var diagnosis: [String: Any] = ["bluetoothAuthorization": "allowedAlways"]
    var pairedResult: [HelperDevice] = []
    var scanResult: [HelperDevice] = []
    var servicesResult: [HelperService] = []
    var openResult: Result<Int, HelperBackendError> = .success(244)
    /// Simulates IOBluetooth completing an open after the backend already reported a failure.
    var openFailureLeavesChannelOpen = false
    var writeError: HelperBackendError?
    var readResults: [Result<Data?, HelperBackendError>] = []

    private(set) var pairedCalls = 0
    private(set) var scanCalls: [TimeInterval] = []
    private(set) var servicesCalls: [(address: String, timeout: TimeInterval)] = []
    private(set) var diagnoseCalls: [String] = []
    private(set) var openCalls: [OpenCall] = []
    private(set) var writes: [Data] = []
    private(set) var writeTimeouts: [TimeInterval] = []
    private(set) var readDeadlines: [TimeInterval] = []
    private(set) var closeCalls = 0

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

    func write(_ data: Data, timeout: TimeInterval) throws {
        writes.append(data)
        writeTimeouts.append(timeout)
        if let writeError { throw writeError }
    }

    func read(until deadline: TimeInterval) throws -> Data? {
        readDeadlines.append(deadline)
        guard !readResults.isEmpty else { return nil }
        switch readResults.removeFirst() {
        case .success(let data): return data
        case .failure(let error): throw error
        }
    }

    func close() {
        closeCalls += 1
        isOpen = false
    }
}

/// Fake backend plus a captured event stream.
final class Harness {
    let backend = FakeBackend()
    private(set) var events: [HelperEvent] = []
    var now: TimeInterval = 1_000
    private(set) var engine: HelperEngine!

    init() {
        engine = HelperEngine(
            backend: backend,
            emit: { [weak self] event in self?.events.append(event) },
            now: { [weak self] in self?.now ?? 0 },
            readWindow: 0.05,
            writeTimeout: 3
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

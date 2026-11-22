import CryptoKit
import Foundation
import XCTest
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

// Shared machinery for the virtual-Fit-4 conformance suite. `fixtures/sim/*.json` is written by
// `cargo run -p huawei-sim --bin huawei-sim-helper -- export --out fixtures/sim`; each suite carries
// one `<area>-dataset` case with the simulator's ground truth and one case per exported request
// (decrypted request payload, decrypted reply batch). The tests replay those replies through the
// production Swift readers and compare the result with the dataset.
//
// Sources: docs/sim.md ("Fixture export"), DataReaderTests.swift (canned-channel approach).

enum SimHex {
    static func data(_ hex: String) -> Data {
        precondition(hex.count % 2 == 0, "odd-length hex string")
        var bytes: [UInt8] = []
        bytes.reserveCapacity(hex.count / 2)
        var index = hex.startIndex
        while index < hex.endIndex {
            let next = hex.index(index, offsetBy: 2)
            guard let byte = UInt8(hex[index..<next], radix: 16) else {
                preconditionFailure("non-hex input")
            }
            bytes.append(byte)
            index = next
        }
        return Data(bytes)
    }

    static func string(_ data: Data) -> String {
        data.map { String(format: "%02x", $0) }.joined()
    }
}

// MARK: - JSON value coercion

func simInt(_ value: Any?) -> Int? {
    if let value = value as? Int { return value }
    return (value as? NSNumber)?.intValue
}

func simDouble(_ value: Any?) -> Double? {
    if let value = value as? Double { return value }
    if let value = value as? Int { return Double(value) }
    return (value as? NSNumber)?.doubleValue
}

func simString(_ value: Any?) -> String? {
    value as? String
}

func simBool(_ value: Any?) -> Bool? {
    if let value = value as? Bool { return value }
    return (value as? NSNumber)?.boolValue
}

func simIntArray(_ value: Any?) -> [Int] {
    (value as? [Any] ?? []).compactMap(simInt)
}

func simDictionary(_ value: Any?) -> [String: Any] {
    value as? [String: Any] ?? [:]
}

func simDescribe(_ value: Any?) -> String {
    guard let value else { return "nil" }
    if let value = value as? String { return "\"\(value)\"" }
    if let value = value as? Bool { return value ? "true" : "false" }
    if let value = value as? Int { return String(value) }
    if let value = value as? Double { return String(value) }
    if let value = value as? [Any] {
        return "[" + value.map { simDescribe($0) }.joined(separator: ", ") + "]"
    }
    if let value = value as? [String: Any] {
        let entries = value.keys.sorted().map { "\($0): \(simDescribe(value[$0]))" }
        return "{" + entries.joined(separator: ", ") + "}"
    }
    return String(describing: value)
}

/// Collects every field where a reader disagrees with the simulator dataset. Each area test keeps
/// one assertion so the coordinator sees the full list at once.
final class SimReport {
    let area: String
    private(set) var problems: [String] = []

    init(area: String) {
        self.area = area
    }

    func fail(_ field: String, expected: Any?, actual: Any?) {
        problems.append("\(area).\(field): expected \(simDescribe(expected)), got \(simDescribe(actual))")
    }

    func expect(_ condition: Bool, _ field: String, _ detail: @autoclosure () -> String) {
        if !condition { problems.append("\(area).\(field): \(detail())") }
    }

    func int(_ field: String, expected: Int?, actual: Int?) {
        if expected != actual { fail(field, expected: expected, actual: actual) }
    }

    func double(_ field: String, expected: Double?, actual: Double?, tolerance: Double = 0.000_001) {
        switch (expected, actual) {
        case (nil, nil):
            return
        case let (expected?, actual?):
            if abs(expected - actual) > tolerance { fail(field, expected: expected, actual: actual) }
        default:
            fail(field, expected: expected, actual: actual)
        }
    }

    func string(_ field: String, expected: String?, actual: String?) {
        if expected != actual { fail(field, expected: expected, actual: actual) }
    }

    func bool(_ field: String, expected: Bool?, actual: Bool?) {
        if expected != actual { fail(field, expected: expected, actual: actual) }
    }

    func equal(_ field: String, expected: Any?, actual: Any?, tolerance: Double = 0) {
        if !Self.matches(expected, actual, tolerance: tolerance) {
            fail(field, expected: expected, actual: actual)
        }
    }

    func unexpectedKeys(_ field: String, actual: [String: Any], allowed: Set<String>) {
        let extra = Set(actual.keys).subtracting(allowed).sorted()
        if !extra.isEmpty { problems.append("\(area).\(field): unexpected keys \(extra.joined(separator: ", "))") }
    }

    func verdict() -> String {
        problems.joined(separator: "\n")
    }

    static func matches(_ expected: Any?, _ actual: Any?, tolerance: Double) -> Bool {
        if expected == nil || expected is NSNull { return actual == nil || actual is NSNull }
        guard let expected else { return actual == nil }
        // JSON booleans and numbers both arrive as NSNumber, so ask CoreFoundation which one it
        // is before the numeric comparison below can treat `true` as 1.
        if CFGetTypeID(expected as CFTypeRef) == CFBooleanGetTypeID() {
            guard let actual, CFGetTypeID(actual as CFTypeRef) == CFBooleanGetTypeID() else { return false }
            return (expected as? NSNumber)?.boolValue == (actual as? NSNumber)?.boolValue
        }
        if let expected = expected as? String { return (actual as? String) == expected }
        if let expected = expected as? [Any] {
            guard let actual = actual as? [Any], actual.count == expected.count else { return false }
            return zip(expected, actual).allSatisfy { matches($0.0, $0.1, tolerance: tolerance) }
        }
        if let expected = expected as? [String: Any] {
            guard let actual = actual as? [String: Any] else { return false }
            return expected.keys.allSatisfy { matches(expected[$0], actual[$0], tolerance: tolerance) }
        }
        if let expected = simDouble(expected) {
            guard let actual = simDouble(actual) else { return false }
            return abs(expected - actual) <= tolerance
        }
        return false
    }
}

// MARK: - Fixture documents

enum SimFixtureError: Error, LocalizedError {
    case unreadable(String)
    case malformed(String)
    case missingCase(suite: String, name: String)

    var errorDescription: String? {
        switch self {
        case .unreadable(let path): return "Cannot read simulator fixture \(path)."
        case .malformed(let reason): return "Malformed simulator fixture: \(reason)"
        case .missingCase(let suite, let name): return "Simulator suite \(suite) has no case \(name)."
        }
    }
}

struct SimCase {
    let name: String
    let source: String
    let input: [String: Any]
    let expected: [String: Any]

    var service: UInt8? { simInt(input["service"]).map { UInt8(truncatingIfNeeded: $0) } }
    var command: UInt8? { simInt(input["command"]).map { UInt8(truncatingIfNeeded: $0) } }
    var requestPayload: Data { SimHex.data(simString(input["payloadHex"]) ?? "") }

    var replyServices: [UInt8] {
        simIntArray(expected["services"]).map { UInt8(truncatingIfNeeded: $0) }
    }

    var replyCommands: [UInt8] {
        simIntArray(expected["commands"]).map { UInt8(truncatingIfNeeded: $0) }
    }

    var replyPayloads: [Data] {
        (expected["payloadsHex"] as? [String] ?? []).map { SimHex.data($0) }
    }

    var replyMessages: [HuaweiMessage] {
        let services = replyServices
        let commands = replyCommands
        let payloads = replyPayloads
        let count = min(services.count, min(commands.count, payloads.count))
        return (0..<count).map { index in
            HuaweiMessage(
                serviceID: services[index],
                commandID: commands[index],
                payload: payloads[index],
                wireData: Data()
            )
        }
    }
}

struct SimSuite {
    let area: String
    let cases: [SimCase]

    func dataset() throws -> [String: Any] {
        guard let dataset = cases.first(where: { $0.name == "\(area)-dataset" }) else {
            throw SimFixtureError.missingCase(suite: "sim.\(area)", name: "\(area)-dataset")
        }
        return dataset.expected
    }

    func require(_ name: String) throws -> SimCase {
        guard let item = cases.first(where: { $0.name == name }) else {
            throw SimFixtureError.missingCase(suite: "sim.\(area)", name: name)
        }
        return item
    }

    func named(_ name: String) -> [SimCase] {
        cases.filter { $0.name == name }
    }
}

enum SimFixtures {
    /// Every suite the simulator exports (docs/sim.md).
    static let areas: [String] = [
        "capabilities", "device", "activity", "sleep", "workouts", "alarms",
        "watchfaces", "apps", "music", "contacts", "files", "p2p",
    ]

    static var root: URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // SimConformance/
            .deletingLastPathComponent() // HuaweiFitCLITests/
            .deletingLastPathComponent() // Tests/
            .deletingLastPathComponent() // macos/
            .deletingLastPathComponent() // repository root
            .appendingPathComponent("fixtures", isDirectory: true)
            .appendingPathComponent("sim", isDirectory: true)
    }

    static func load(_ area: String) throws -> SimSuite {
        let url = root.appendingPathComponent("\(area).json")
        guard let data = try? Data(contentsOf: url) else {
            throw SimFixtureError.unreadable(url.path)
        }
        let object = try JSONSerialization.jsonObject(with: data)
        guard let document = object as? [String: Any],
              let identifier = document["suite"] as? String,
              identifier == "sim.\(area)",
              let rawCases = document["cases"] as? [[String: Any]] else {
            throw SimFixtureError.malformed("\(area).json is not a sim fixture suite")
        }
        let cases = rawCases.compactMap { raw -> SimCase? in
            guard let name = raw["name"] as? String else { return nil }
            return SimCase(
                name: name,
                source: raw["source"] as? String ?? "",
                input: raw["input"] as? [String: Any] ?? [:],
                expected: raw["expected"] as? [String: Any] ?? [:]
            )
        }
        return SimSuite(area: area, cases: cases)
    }
}

// MARK: - Canned virtual watch

/// Byte transport that answers writes from a script instead of a watch. Requests are decrypted
/// with the fixed conformance key so tests can check what the reader sent; replies are plaintext
/// TLV, which `HuaweiDataChannel` accepts (the Fit 4 answers some reads in plaintext too).
final class SimWatch: HuaweiByteTransport {
    struct Request {
        let service: UInt8
        let command: UInt8
        let payload: Data
    }

    static let key = Data(repeating: 0x11, count: 16)

    private var decoder = HuaweiFrameDecoder()
    private var incoming: [Data] = []
    private(set) var requests: [Request] = []
    private(set) var isClosed = false
    var handler: ((Request) throws -> [HuaweiMessage])?

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        for message in try decoder.append(bytes) {
            let payload = try plaintext(message.payload)
            let request = Request(service: message.serviceID, command: message.commandID, payload: payload)
            requests.append(request)
            guard let handler else { continue }
            for reply in try handler(request) {
                let frames = try HuaweiFrameEncoder.encode(
                    serviceID: reply.serviceID,
                    commandID: reply.commandID,
                    payload: reply.payload
                )
                incoming.append(contentsOf: frames)
            }
        }
    }

    func read(until deadline: TimeInterval) throws -> Data? {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard !incoming.isEmpty else { return nil }
        return incoming.removeFirst()
    }

    func close() { isClosed = true }

    func requests(service: UInt8, command: UInt8) -> [Request] {
        requests.filter { $0.service == service && $0.command == command }
    }

    private func plaintext(_ payload: Data) throws -> Data {
        guard HuaweiEnvelopeCipher.isEncryptedEnvelope(payload) else { return payload }
        return try HuaweiTransactionCrypto.decryptEnvelope(
            payload: payload,
            key: Self.key,
            method: HuaweiEncryptionMethod.aesCBC.rawValue
        )
    }
}

/// Per `service/command` FIFO of exported reply batches. Cases are consumed in fixture order,
/// which matches the order the readers issue repeated requests (record index 0, 1, …).
final class SimScript {
    private var queues: [String: [[HuaweiMessage]]] = [:]

    func add(_ fixtureCase: SimCase) {
        guard let service = fixtureCase.service, let command = fixtureCase.command else { return }
        queues["\(service)/\(command)", default: []].append(fixtureCase.replyMessages)
    }

    func add(_ fixtureCases: [SimCase]) {
        for fixtureCase in fixtureCases { add(fixtureCase) }
    }

    func take(service: UInt8, command: UInt8) -> [HuaweiMessage] {
        let key = "\(service)/\(command)"
        guard var queue = queues[key], !queue.isEmpty else { return [] }
        let messages = queue.removeFirst()
        queues[key] = queue
        return messages
    }

    var consume: (SimWatch.Request) -> [HuaweiMessage] {
        { [self] request in take(service: request.service, command: request.command) }
    }
}

struct SimChannel {
    let watch: SimWatch
    let channel: HuaweiDataChannel
}

private struct SimClock: HuaweiClock {
    var now: TimeInterval { 0 }
}

func makeSimChannel(_ watch: SimWatch) throws -> SimChannel {
    let session = HuaweiCommandSession(transport: watch, clock: SimClock(), timeout: 5)
    let channel = try HuaweiDataChannel(
        wire: session,
        key: SimWatch.key,
        encryptionMethod: HuaweiEncryptionMethod.aesCBC.rawValue,
        supportType: 0x00,
        requestTimeout: 2
    )
    return SimChannel(watch: watch, channel: channel)
}

extension SimReport {
    /// Compares the request the reader actually sent with the payload the simulator exported for
    /// the same request. A difference is a conformance finding: either the export recorded a
    /// minimal request or the reader encodes something else.
    func request(_ field: String, expected: SimCase, watch: SimWatch) {
        guard let service = expected.service, let command = expected.command else { return }
        guard let sent = watch.requests(service: service, command: command).first else {
            problems.append("\(area).\(field): the reader never sent \(String(format: "%02x/%02x", service, command))")
            return
        }
        equal(field, expected: SimHex.string(expected.requestPayload), actual: SimHex.string(sent.payload))
    }
}

extension SimFixtures {
    /// Capability set from the simulator's `sim.capabilities` dataset. Readers that gate on
    /// capabilities are fed the same advertisement the simulator reports.
    static func capabilities() throws -> HuaweiCapabilities {
        let dataset = try load("capabilities").dataset()
        let services = Set(simIntArray(dataset["services"]).map { UInt8(truncatingIfNeeded: $0) })
        var commands: [UInt8: Set<UInt8>] = [:]
        for (key, value) in simDictionary(dataset["commands"]) {
            let digits = key.hasPrefix("0x") ? String(key.dropFirst(2)) : key
            guard let service = UInt8(digits, radix: 16) else { continue }
            commands[service] = Set(simIntArray(value).map { UInt8(truncatingIfNeeded: $0) })
        }
        let expanded = Set(simIntArray(dataset["expandedBits"]).map { UInt16(truncatingIfNeeded: $0) })
        return HuaweiCapabilities(
            supportedServices: services,
            supportedCommandsByService: commands,
            expandedCapabilityIDs: expanded
        )
    }
}

// MARK: - Exported transfer replay

/// Replays exported request/reply cases by matching each reader request to a case with the same
/// decrypted payload. A block request that changed shape is therefore reported as `unmatched`
/// instead of silently receiving the wrong reply.
final class SimReplay {
    let watch = SimWatch()
    private(set) var sent: [String] = []
    private(set) var unmatched: [String] = []
    private let replies: [String: [HuaweiMessage]]

    init(cases: [SimCase]) {
        replies = Dictionary(
            cases.map { (SimHex.string($0.requestPayload), $0.replyMessages) },
            uniquingKeysWith: { first, _ in first }
        )
        watch.handler = { [self] request in
            let key = SimHex.string(request.payload)
            sent.append(key)
            guard let reply = replies[key] else {
                unmatched.append(key)
                return []
            }
            return reply
        }
    }

    func channel() throws -> HuaweiDataChannel {
        try makeSimChannel(watch).channel
    }
}

/// Lowercase SHA-256 of reassembled file bytes, the form the dataset truth uses.
func simSha256Hex(_ data: Data) -> String {
    Data(SHA256.hash(data: data)).map { String(format: "%02x", $0) }.joined()
}

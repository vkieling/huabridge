import Foundation
import XCTest
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

// Shared machinery for the Phase 0b fixture exporter. These files run only from the test target;
// expected values are produced by calling the same Swift code the CLI uses, never by hand.

struct FixtureCase {
    let name: String
    let source: String
    let input: Any
    let expected: Any

    var dictionary: [String: Any] {
        ["name": name, "source": source, "input": input, "expected": expected]
    }
}

struct FixtureSuite {
    let group: String
    let name: String
    let generatedBy: String
    var cases: [FixtureCase]

    var identifier: String { "\(group).\(name)" }

    var dictionary: [String: Any] {
        [
            "schema": 1,
            "suite": identifier,
            "generatedBy": generatedBy,
            "cases": cases.map(\.dictionary),
        ]
    }
}

enum FixtureJSON {
    /// Canonical on-disk encoding: sorted keys, pretty-printed, one trailing newline.
    static func encode(_ object: Any) throws -> Data {
        var data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .prettyPrinted])
        data.append(0x0a)
        return data
    }

    static func hex(_ data: Data) -> String {
        data.map { String(format: "%02x", $0) }.joined()
    }

    static func data(hex: String) -> Data {
        precondition(hex.count % 2 == 0, "odd-length hex input")
        var data = Data()
        data.reserveCapacity(hex.count / 2)
        var index = hex.startIndex
        while index < hex.endIndex {
            let next = hex.index(index, offsetBy: 2)
            guard let byte = UInt8(hex[index..<next], radix: 16) else {
                preconditionFailure("non-hex input")
            }
            data.append(byte)
            index = next
        }
        return data
    }

    static func be(_ value: Int, width: Int) -> Data {
        var bytes: [UInt8] = []
        for shift in stride(from: (width - 1) * 8, through: 0, by: -8) {
            bytes.append(UInt8(truncatingIfNeeded: value >> shift))
        }
        return Data(bytes)
    }

    static func le(_ value: Int, width: Int) -> Data {
        var bytes: [UInt8] = []
        for shift in stride(from: 0, through: (width - 1) * 8, by: 8) {
            bytes.append(UInt8(truncatingIfNeeded: value >> shift))
        }
        return Data(bytes)
    }

    static func leFloat(_ value: Float) -> Data {
        var bits = value.bitPattern.littleEndian
        return withUnsafeBytes(of: &bits) { Data($0) }
    }

    static func leDouble(_ value: Double) -> Data {
        var bits = value.bitPattern.littleEndian
        return withUnsafeBytes(of: &bits) { Data($0) }
    }

    static func tlv(_ fields: [(tag: UInt8, value: Data)]) -> Data {
        HuaweiTLV.encode(fields)
    }

    static func nested(_ tag: UInt8, _ fields: [(tag: UInt8, value: Data)]) -> Data {
        HuaweiTLV.encode([(tag, HuaweiTLV.encode(fields))])
    }

    /// JSON-safe description of a parsed TLV.
    static func fields(_ tlv: HuaweiTLV) -> [[String: Any]] {
        tlv.values.map { ["tag": Int($0.tag), "valueHex": hex($0.value)] }
    }

    static func sortedHex(_ values: Set<UInt8>) -> [Int] {
        values.sorted().map(Int.init)
    }

    static func sortedCommands(_ commands: [UInt8: Set<UInt8>]) -> [String: [Int]] {
        var result: [String: [Int]] = [:]
        for (service, values) in commands {
            result[String(service)] = values.sorted().map(Int.init)
        }
        return result
    }

    static func sortedBits(_ values: Set<UInt16>) -> [Int] {
        values.sorted().map(Int.init)
    }
}

/// Deterministic randomness: each call returns the next byte values, 1, 2, 3 … (wrapping at 255).
final class FixtureRandom {
    private var next: UInt8
    private(set) var calls: [Int] = []

    init(start: UInt8 = 0) { self.next = start }

    func bytes(_ count: Int) -> Data {
        calls.append(count)
        var data = Data()
        for _ in 0..<count {
            next &+= 1
            data.append(next)
        }
        return data
    }

    var closure: (Int) throws -> Data { { self.bytes($0) } }
}

/// Classifies a thrown Swift error by its enum case so the Rust port can assert the same branch.
enum FixtureErrorKind {
    static func name(_ error: Error) -> String {
        switch error {
        case let error as HuaweiProtocolError:
            switch error {
            case .malformed: return "malformed"
            case .unsupported: return "unsupported"
            case .checksum: return "checksum"
            }
        case let error as HuaweiTransactionCryptoError:
            switch error {
            case .unsupportedEncryptionMethod: return "unsupportedEncryptionMethod"
            case .invalidKeyLength: return "invalidKeyLength"
            case .invalidIVLength: return "invalidIVLength"
            case .malformedEnvelope: return "malformedEnvelope"
            case .cryptographicOperationFailed: return "cryptographicOperationFailed"
            case .invalidBluetoothAddress: return "invalidBluetoothAddress"
            }
        case let error as HuaweiAuthenticationError:
            switch error {
            case .invalidNonce: return "invalidNonce"
            case .invalidSecretKey: return "invalidSecretKey"
            case .missingSecretKey: return "missingSecretKey"
            case .malformedResponse: return "malformedResponse"
            case .rejectedResponse: return "rejectedResponse"
            case .unsupportedMode: return "unsupportedMode"
            case .unsupportedNegotiatedType: return "unsupportedNegotiatedType"
            case .unsupportedAuthenticationVersion: return "unsupportedAuthenticationVersion"
            case .unsupportedAuthenticationAlgorithm: return "unsupportedAuthenticationAlgorithm"
            }
        case let error as HuaweiAuthenticationExchangeError:
            switch error {
            case .ambiguousDeviceStatus: return "ambiguousDeviceStatus"
            case .malformedPacket: return "malformedPacket"
            case .invalidBondCredential: return "invalidBondCredential"
            case .unsupportedBondingStatus: return "unsupportedBondingStatus"
            }
        case let error as HuaweiCapabilityError:
            switch error {
            case .missingServiceList: return "missingServiceList"
            case .malformedServiceList: return "malformedServiceList"
            case .serviceNotAdvertised: return "serviceNotAdvertised"
            case .malformedCommandList: return "malformedCommandList"
            case .commandListMissingService: return "commandListMissingService"
            case .expandedCapabilitiesUnavailable: return "expandedCapabilitiesUnavailable"
            case .malformedExpandedCapabilities: return "malformedExpandedCapabilities"
            }
        case let error as HuaweiAccountCommandError:
            switch error {
            case .invalidAccountID: return "invalidAccountID"
            case .unsupportedCapabilities: return "unsupportedCapabilities"
            }
        case let error as HuaweiDataError:
            switch error {
            case .unsupported: return "unsupported"
            case .malformed: return "malformed"
            case .watchError(let code, _): return "watchError(\(code))"
            }
        case let error as HuaweiFileDownloadError:
            switch error {
            case .invalidSize: return "invalidSize"
            case .noData: return "noData"
            case .incomplete: return "incomplete"
            case .fileMismatch: return "fileMismatch"
            }
        case let error as HuaweiCommandSessionError:
            switch error {
            case .timeout: return "timeout"
            case .closed: return "closed"
            case .transportReleased: return "transportReleased"
            case .emptyRead: return "emptyRead"
            case .requestAlreadyInFlight: return "requestAlreadyInFlight"
            case .ambiguousResponseCorrelation: return "ambiguousResponseCorrelation"
            case .invalidCorrelationMatcher: return "invalidCorrelationMatcher"
            case .tooManyUnmatchedMessages: return "tooManyUnmatchedMessages"
            case .unexpectedMessage: return "unexpectedMessage"
            case .duplicateResponse: return "duplicateResponse"
            }
        case let error as HuaweiCredentialLifecycleError:
            switch error {
            case .accountMismatch: return "accountMismatch"
            case .credentialAlreadyVerified: return "credentialAlreadyVerified"
            case .authenticationModeUnavailable: return "authenticationModeUnavailable"
            case .credentialModeMismatch: return "credentialModeMismatch"
            case .promotionEvidenceDoesNotMatchMode: return "promotionEvidenceDoesNotMatchMode"
            case .pendingCredentialExists: return "pendingCredentialExists"
            case .noPendingCredential: return "noPendingCredential"
            case .invalidCredentialRecord: return "invalidCredentialRecord"
            }
        case let error as HuaweiCredentialStoreError:
            switch error {
            case .keychain: return "keychain"
            case .missingDeviceAddress: return "missingDeviceAddress"
            case .invalidDeviceAddress: return "invalidDeviceAddress"
            case .invalidClientIdentity: return "invalidClientIdentity"
            case .invalidFile: return "invalidFile"
            }
        case let error as HuaweiHiChainClassicError:
            switch error {
            case .invalidOperation: return "invalidOperation"
            case .invalidIdentity: return "invalidIdentity"
            case .invalidPinCode: return "invalidPinCode"
            case .malformedResponse: return "malformedResponse"
            case .unexpectedResponseStep: return "unexpectedResponseStep"
            case .peerProofRejected: return "peerProofRejected"
            case .unsupportedResponseType: return "unsupportedResponseType"
            case .invalidCredential: return "invalidCredential"
            }
        case let error as HuaweiPairingCoordinatorError:
            switch error {
            case .invalidTransition: return "invalidTransition"
            case .explicitConsentRequired: return "explicitConsentRequired"
            case .authenticationRequired: return "authenticationRequired"
            case .accountSubmissionNotReady: return "accountSubmissionNotReady"
            case .bondRequiredForReconnect: return "bondRequiredForReconnect"
            case .bondStatusDoesNotMatchIntent: return "bondStatusDoesNotMatchIntent"
            }
        case let error as MockWatchError:
            switch error {
            case .commandOutOfOrder: return "commandOutOfOrder"
            case .forbiddenCommand: return "forbiddenCommand"
            case .malformedRequest: return "malformedRequest"
            case .invalidClientProof: return "invalidClientProof"
            }
        default:
            if let error = error as? CocoaError { return "cocoaError(\(error.errorCode))" }
            return String(describing: type(of: error))
        }
    }

    static func fixture(_ error: Error) -> [String: Any] {
        ["kind": name(error), "description": error.localizedDescription]
    }
}

/// A byte transport that records both directions of a synthetic conversation and answers through
/// a caller-supplied peer. Replies are recorded as decoded messages, never as opaque bytes.
final class FixtureTransport: HuaweiByteTransport {
    final class Clock: HuaweiClock {
        private(set) var now: TimeInterval = 0
        func advance(to time: TimeInterval) { now = max(now, time) }
    }

    let clock: Clock
    private var decoder = HuaweiFrameDecoder()
    private var incoming: [Data] = []
    private(set) var isClosed = false
    private(set) var transcript: [[String: Any]] = []
    var sliceSize = 244

    /// Peer implementation returning already-framed response bytes.
    var rawResponder: ((HuaweiMessage) throws -> Data)?
    /// Peer implementation returning decoded response messages; the transport frames them.
    var responder: ((HuaweiMessage) throws -> [HuaweiMessage])?

    init(clock: Clock = Clock()) {
        self.clock = clock
    }

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
        for message in try decoder.append(bytes) {
            transcript.append([
                "from": "client",
                "service": Int(message.serviceID),
                "command": Int(message.commandID),
                "payloadHex": FixtureJSON.hex(message.payload),
            ])
            if let rawResponder {
                let response = try rawResponder(message)
                if !response.isEmpty {
                    recordWatchMessages(in: response)
                    incoming.append(response)
                }
            } else if let responder {
                for reply in try responder(message) {
                    record(message: reply, from: "watch")
                    incoming.append(try frame(reply))
                }
            }
        }
    }

    func read(until deadline: TimeInterval) throws -> Data? {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard !incoming.isEmpty else {
            clock.advance(to: deadline)
            return nil
        }
        return incoming.removeFirst()
    }

    func close() { isClosed = true }

    private func recordWatchMessages(in bytes: Data) {
        var local = HuaweiFrameDecoder()
        guard let messages = try? local.append(bytes) else { return }
        for message in messages { record(message: message, from: "watch") }
    }

    private func record(message: HuaweiMessage, from: String) {
        transcript.append([
            "from": from,
            "service": Int(message.serviceID),
            "command": Int(message.commandID),
            "payloadHex": FixtureJSON.hex(message.payload),
        ])
    }

    private func frame(_ message: HuaweiMessage) throws -> Data {
        try HuaweiFrameEncoder.encode(
            serviceID: message.serviceID,
            commandID: message.commandID,
            payload: message.payload,
            sliceSize: sliceSize
        ).reduce(into: Data()) { $0.append($1) }
    }
}

struct FixtureChannel {
    let transport: FixtureTransport
    let session: HuaweiCommandSession
    let channel: HuaweiDataChannel
}

func makeFixtureChannel(
    supportType: UInt8 = 0x00,
    encryptionMethod: UInt8 = 0x00,
    random: FixtureRandom = FixtureRandom(),
    responder: @escaping (HuaweiMessage) throws -> [HuaweiMessage]
) throws -> FixtureChannel {
    let transport = FixtureTransport()
    transport.responder = responder
    let session = HuaweiCommandSession(transport: transport, clock: transport.clock, timeout: 5)
    let channel = try HuaweiDataChannel(
        wire: session,
        key: Data(repeating: 0x11, count: 16),
        encryptionMethod: encryptionMethod,
        supportType: supportType,
        requestTimeout: 2,
        random: random.closure
    )
    return FixtureChannel(transport: transport, session: session, channel: channel)
}

/// Credential store wrapper that records lifecycle events as semantic fixture entries.
final class RecordingCredentialStore: HuaweiCredentialStore {
    private var values: [String: Data] = [:]
    private(set) var events: [[String: Any]] = []

    private func key(_ slot: HuaweiCredentialSlot, _ address: String?) -> String {
        "\(slot.rawValue):\(address ?? "global")"
    }

    func read(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws -> Data? {
        values[key(slot, deviceAddress)]
    }

    func write(_ value: Data, to slot: HuaweiCredentialSlot, deviceAddress: String?) throws {
        values[key(slot, deviceAddress)] = value
        events.append(describe(.write, slot: slot, address: deviceAddress, value: value))
    }

    func delete(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws {
        values.removeValue(forKey: key(slot, deviceAddress))
        events.append(["event": "delete", "slot": slot.rawValue, "deviceAddress": deviceAddress ?? ""])
    }

    func resetEvents() { events.removeAll() }

    private func describe(_ action: FixtureCredentialAction, slot: HuaweiCredentialSlot, address: String?, value: Data) -> [String: Any] {
        var entry: [String: Any] = [
            "event": action.rawValue,
            "slot": slot.rawValue,
            "deviceAddress": address ?? "",
        ]
        switch slot {
        case .pendingAuthCredential, .persistentAuthCredential:
            if let object = try? JSONSerialization.jsonObject(with: value) as? [String: Any] {
                if let base64 = object["credential"] as? String, let credential = Data(base64Encoded: base64) {
                    entry["credentialHex"] = FixtureJSON.hex(credential)
                }
                if let fingerprint = object["accountFingerprint"] as? String {
                    entry["accountFingerprint"] = fingerprint
                }
                if let mode = object["authenticationMode"] as? [String: Any] {
                    var names: [String: Any] = [:]
                    if let path = mode["path"] as? String { names["path"] = path }
                    if let support = mode["supportType"] as? Int { names["supportType"] = support }
                    if let authMode = mode["authenticationMode"] as? Int { names["authenticationMode"] = authMode }
                    entry["authenticationMode"] = names
                }
            } else {
                entry["valueHex"] = FixtureJSON.hex(value)
            }
        default:
            entry["valueHex"] = FixtureJSON.hex(value)
        }
        return entry
    }
}

enum FixtureCredentialAction: String {
    case write
    case delete
}

/// Runs a throwing expression and captures either its value or the classified error.
func fixtureAttempt<T>(_ body: () throws -> T) -> (value: T?, error: Error?) {
    do {
        return (try body(), nil)
    } catch {
        return (nil, error)
    }
}

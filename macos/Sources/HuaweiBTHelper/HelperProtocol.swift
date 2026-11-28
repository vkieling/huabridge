import Foundation

/// NDJSON request and event types for `huabridge-bt-helper`.
///
/// Contract: `docs/helper-protocol.md`. This file is deliberately free of IOBluetooth so the
/// codec and dispatch can be tested offline. The request-name key is not named by the document;
/// this implementation accepts `request`, `method` and `cmd` so a client can use either spelling.
enum HelperErrorCode: String, Equatable {
    case permissionDenied = "permission_denied"
    case notFound = "not_found"
    case timeout
    case sdpFailed = "sdp_failed"
    case openFailed = "open_failed"
    case notOpen = "not_open"
    case busy
    case io
    case badRequest = "bad_request"
}

enum HelperCloseReason: String, Equatable {
    case remote
    case local
    case error
}

enum HelperDeviceKind: String, Equatable {
    case classic
    case le
}

struct HelperDevice: Equatable {
    let address: String
    let name: String
    let kind: HelperDeviceKind

    var json: [String: Any] {
        ["address": address, "name": name, "kind": kind.rawValue]
    }
}

struct HelperService: Equatable {
    let uuid: String
    let name: String?
    let rfcommChannel: UInt8?

    var json: [String: Any] {
        var object: [String: Any] = ["uuid": uuid]
        if let name { object["name"] = name }
        if let rfcommChannel { object["rfcomm_channel"] = Int(rfcommChannel) }
        return object
    }
}

enum HelperRequestKind: Equatable {
    case diagnose(address: String)
    case pairedDevices
    case scan(timeout: TimeInterval)
    case services(address: String, timeout: TimeInterval)
    case open(address: String, serviceUUIDBytes: [UInt8], channel: UInt8?, timeout: TimeInterval)
    case write(Data)
    case close
}

struct HelperRequest: Equatable {
    let id: Int
    let kind: HelperRequestKind
}

struct HelperFailure: Equatable {
    let code: HelperErrorCode
    let message: String
}

enum HelperEvent: Equatable {
    case hello
    case result(id: Int, ok: Bool, payload: [String: Any], failure: HelperFailure?)
    case data(Data)
    case closed(reason: HelperCloseReason)
    case error(HelperErrorCode)

    static func == (lhs: HelperEvent, rhs: HelperEvent) -> Bool {
        switch (lhs, rhs) {
        case (.hello, .hello):
            return true
        case let (.result(lid, lok, lpayload, lfailure), .result(rid, rok, rpayload, rfailure)):
            return lid == rid && lok == rok && lfailure == rfailure
                && NSDictionary(dictionary: lpayload) == NSDictionary(dictionary: rpayload)
        case let (.data(lbytes), .data(rbytes)):
            return lbytes == rbytes
        case let (.closed(lreason), .closed(rreason)):
            return lreason == rreason
        case let (.error(lcode), .error(rcode)):
            return lcode == rcode
        default:
            return false
        }
    }
}

/// A parsed request line, or the id and reason for a line that cannot be answered as a request.
enum HelperRequestParse: Equatable {
    case request(HelperRequest)
    case invalid(id: Int, message: String)
}

enum HelperProtocol {
    static let version = 1
    static let platform = "macos"

    /// `BluetoothClient.huaweiServiceUUID` (macos/Sources/HuaweiWatchMacBT/BluetoothClient.swift).
    static let huaweiServiceUUID = "82FF3820-8411-400C-B85A-55BDB32CF060"
    static let huaweiServiceUUIDBytes: [UInt8] = [
        0x82, 0xff, 0x38, 0x20, 0x84, 0x11, 0x40, 0x0c,
        0xb8, 0x5a, 0x55, 0xbd, 0xb3, 0x2c, 0xf0, 0x60,
    ]

    /// Defaults mirror the Swift CLI (`--timeout` defaults to 12 s, `scan` is bounded the same way).
    static let defaultScanTimeout: TimeInterval = 10
    static let defaultServicesTimeout: TimeInterval = 12
    static let defaultOpenTimeout: TimeInterval = 12
    /// `write` carries no timeout in the contract; use the CLI's default command timeout.
    static let defaultWriteTimeout: TimeInterval = 12
    static let maximumTimeout: TimeInterval = 120

    /// Largest decoded `write` payload the helper accepts.
    ///
    /// One `write` is one command frame; the Rust frame decoder's own ceiling is 1 MiB, so 2 MiB
    /// leaves room for the envelope while keeping a hostile client from allocating without bound.
    static let maximumWriteBytes = 2 * 1024 * 1024
    /// Largest base64 string accepted for one `write`, including padding.
    static let maximumWriteBase64Characters = (maximumWriteBytes / 3) * 4 + 4
    /// Largest stdin request line the helper buffers.
    ///
    /// A base64 `write` at [`maximumWriteBytes`] is under 2.8 MB; 4 MiB leaves room for JSON keys
    /// and still bounds the mailbox before the line is parsed.
    static let maximumRequestLineBytes = 4 * 1024 * 1024

    static let requestNameKeys = ["request", "method", "cmd"]

    // MARK: - Requests

    static func parse(line: String) -> HelperRequestParse {
        let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return .invalid(id: 0, message: "empty request line") }
        guard let data = trimmed.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data),
              let dictionary = object as? [String: Any] else {
            return .invalid(id: 0, message: "request is not a JSON object")
        }

        let id: Int
        if let value = dictionary["id"] {
            guard let parsed = integer(value) else {
                return .invalid(id: 0, message: "id must be an integer")
            }
            id = parsed
        } else {
            return .invalid(id: 0, message: "id is required")
        }
        guard let name = requestName(dictionary) else {
            return .invalid(id: id, message: "request is missing its name")
        }

        do {
            switch name {
            case "diagnose":
                return .request(HelperRequest(id: id, kind: .diagnose(address: try requiredAddress(dictionary))))
            case "paired_devices":
                return .request(HelperRequest(id: id, kind: .pairedDevices))
            case "scan":
                let timeout = try timeout(dictionary, default: defaultScanTimeout)
                return .request(HelperRequest(id: id, kind: .scan(timeout: timeout)))
            case "services":
                let address = try requiredAddress(dictionary)
                let timeout = try timeout(dictionary, default: defaultServicesTimeout)
                return .request(HelperRequest(id: id, kind: .services(address: address, timeout: timeout)))
            case "open":
                let address = try requiredAddress(dictionary)
                let serviceUUIDBytes = try uuidBytes(dictionary)
                let channel = try optionalChannel(dictionary)
                let timeout = try timeout(dictionary, default: defaultOpenTimeout)
                return .request(HelperRequest(
                    id: id,
                    kind: .open(
                        address: address,
                        serviceUUIDBytes: serviceUUIDBytes,
                        channel: channel,
                        timeout: timeout
                    )
                ))
            case "write":
                return .request(HelperRequest(id: id, kind: .write(try base64Data(dictionary))))
            case "close":
                return .request(HelperRequest(id: id, kind: .close))
            default:
                return .invalid(id: id, message: "unknown request")
            }
        } catch let error as HelperParseError {
            return .invalid(id: id, message: error.message)
        } catch {
            return .invalid(id: id, message: "invalid request")
        }
    }

    private static func requestName(_ dictionary: [String: Any]) -> String? {
        for key in requestNameKeys {
            if let name = dictionary[key] as? String, !name.isEmpty { return name }
        }
        return nil
    }

    private static func requiredAddress(_ dictionary: [String: Any]) throws -> String {
        guard let address = dictionary["address"] as? String,
              !address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw HelperParseError("address is required")
        }
        return address
    }

    private static func timeout(_ dictionary: [String: Any], default defaultValue: TimeInterval) throws -> TimeInterval {
        guard let value = dictionary["timeout_ms"] else { return defaultValue }
        guard let number = number(value) else { throw HelperParseError("timeout_ms must be a number") }
        let milliseconds = number.doubleValue
        guard milliseconds > 0, milliseconds <= maximumTimeout * 1000 else {
            throw HelperParseError("timeout_ms must be greater than 0 and at most 120000")
        }
        return milliseconds / 1000
    }

    private static func uuidBytes(_ dictionary: [String: Any]) throws -> [UInt8] {
        guard let value = dictionary["uuid"] else { return huaweiServiceUUIDBytes }
        guard let string = value as? String, let bytes = parseUUID(string) else {
            throw HelperParseError("uuid is not a valid 128-bit UUID")
        }
        return bytes
    }

    private static func optionalChannel(_ dictionary: [String: Any]) throws -> UInt8? {
        guard let value = dictionary["channel"] else { return nil }
        guard let number = number(value), number.doubleValue == number.doubleValue.rounded(),
              number.intValue >= 1, number.intValue <= 30 else {
            throw HelperParseError("channel must be an integer between 1 and 30")
        }
        return UInt8(number.intValue)
    }

    private static func base64Data(_ dictionary: [String: Any]) throws -> Data {
        guard let value = dictionary["b64"] as? String else { throw HelperParseError("b64 is required") }
        guard value.utf8.count <= maximumWriteBase64Characters else {
            throw HelperParseError("b64 is larger than the 2 MiB write limit")
        }
        guard let data = Data(base64Encoded: value, options: []) else {
            throw HelperParseError("b64 is not valid base64")
        }
        guard data.count <= maximumWriteBytes else {
            throw HelperParseError("b64 is larger than the 2 MiB write limit")
        }
        return data
    }

    static func parseUUID(_ string: String) -> [UInt8]? {
        let hex = string.replacingOccurrences(of: "-", with: "")
        guard hex.count == 32, let bytes = hexBytes(hex) else { return nil }
        return bytes
    }

    private static func hexBytes(_ hex: String) -> [UInt8]? {
        var bytes: [UInt8] = []
        bytes.reserveCapacity(hex.count / 2)
        var index = hex.startIndex
        while index < hex.endIndex {
            guard let next = hex.index(index, offsetBy: 2, limitedBy: hex.endIndex) else { return nil }
            guard let byte = UInt8(hex[index..<next], radix: 16) else { return nil }
            bytes.append(byte)
            index = next
        }
        return bytes.count == hex.count / 2 ? bytes : nil
    }

    private static func integer(_ value: Any?) -> Int? {
        guard let number = number(value) else { return nil }
        let double = number.doubleValue
        guard double == double.rounded(), double >= Double(Int.min), double <= Double(Int.max) else {
            return nil
        }
        return number.intValue
    }

    /// JSON numbers only: `JSONSerialization` also boxes booleans as `NSNumber`.
    private static func number(_ value: Any?) -> NSNumber? {
        guard let value, let number = value as? NSNumber else { return nil }
        if CFGetTypeID(number) == CFBooleanGetTypeID() { return nil }
        return number
    }

    // MARK: - Events

    static func encodeLine(_ event: HelperEvent) -> String {
        var object: [String: Any]
        switch event {
        case .hello:
            object = ["event": "hello", "version": version, "platform": platform]
        case let .result(id, ok, payload, failure):
            object = payload
            object["event"] = "result"
            object["id"] = id
            object["ok"] = ok
            if let failure {
                object["error"] = ["code": failure.code.rawValue, "message": failure.message]
            }
        case let .data(bytes):
            object = ["event": "data", "b64": bytes.base64EncodedString()]
        case let .closed(reason):
            object = ["event": "closed", "reason": reason.rawValue]
        case let .error(code):
            object = ["event": "error", "code": code.rawValue]
        }

        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]),
              let line = String(data: data, encoding: .utf8) else {
            return #"{"event":"error","code":"io"}"#
        }
        return line
    }
}

private struct HelperParseError: Error {
    let message: String

    init(_ message: String) {
        self.message = message
    }
}

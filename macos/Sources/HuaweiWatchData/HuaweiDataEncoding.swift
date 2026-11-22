import Foundation
import HuaweiWatchCore

public enum HuaweiDataError: Error, LocalizedError, Equatable {
    case unsupported(String)
    case malformed(String)
    case watchError(code: UInt32, request: String)

    public var errorDescription: String? {
        switch self {
        case .unsupported(let what): return "This watch does not advertise \(what)."
        case .malformed(let what): return "Malformed Huawei data: \(what)"
        case .watchError(let code, let request): return String(format: "The watch rejected %@ (0x%08x).", request, code)
        }
    }
}

/// TLV helpers shared by the readers. Huawei integers are big-endian; nested containers are
/// carried as a TLV value under a container tag (usually `0x81`/`0x82`/`0x83`/`0x84`).
enum HuaweiDataEncoding {
    static func bigEndian(_ value: UInt16, width: Int) -> Data {
        bigEndian(UInt64(value), width: width)
    }

    static func bigEndian(_ value: Int, width: Int) -> Data {
        bigEndian(UInt64(value), width: width)
    }

    static func bigEndian(_ value: UInt32, width: Int) -> Data {
        var big = value.bigEndian
        let bytes = withUnsafeBytes(of: &big) { Data($0) }
        return bytes.suffix(width)
    }

    static func bigEndian(_ value: UInt64, width: Int) -> Data {
        var big = value.bigEndian
        let bytes = withUnsafeBytes(of: &big) { Data($0) }
        return bytes.suffix(width)
    }

    /// Protocol timestamps are unsigned 32-bit seconds. Dates before 1970 or after 2106 must not
    /// trap, so they are clamped instead.
    static func epoch(_ date: Date) -> UInt32 {
        let seconds = date.timeIntervalSince1970
        if seconds <= 0 { return 0 }
        if seconds >= Double(UInt32.max) { return UInt32.max }
        return UInt32(seconds)
    }

    static func container(_ tag: UInt8, _ fields: [(tag: UInt8, value: Data)]) -> Data {
        HuaweiTLV.encode([(tag, HuaweiTLV.encode(fields))])
    }

    static func int(_ data: Data) -> Int? {
        guard !data.isEmpty, data.count <= 8 else { return nil }
        var value: UInt64 = 0
        for byte in data { value = (value << 8) | UInt64(byte) }
        return Int(value)
    }

    static func signedInt(_ data: Data, width: Int = 4) -> Int32? {
        guard data.count >= width, width <= 4 else { return nil }
        var value: UInt32 = 0
        for byte in data.prefix(width) { value = (value << 8) | UInt32(byte) }
        return Int32(bitPattern: value)
    }

    static func double(_ data: Data) -> Double? {
        guard data.count == 8 else { return nil }
        var bits: UInt64 = 0
        for byte in data { bits = (bits << 8) | UInt64(byte) }
        return Double(bitPattern: bits)
    }

    static func string(_ data: Data) -> String? {
        String(data: data, encoding: .utf8)
    }

    static func bool(_ data: Data) -> Bool? {
        guard let value = int(data) else { return nil }
        return value != 0
    }

    /// `0x7f` is the unified error/result tag: 0x000186A0 (100000) means OK.
    static func checkError(_ tlv: HuaweiTLV, request: String) throws {
        guard let raw = tlv.firstValue(for: 0x7f), let code = int(raw) else { return }
        guard code == 100_000 else { throw HuaweiDataError.watchError(code: UInt32(code), request: request) }
    }

    static func nested(_ tlv: HuaweiTLV, tag: UInt8) throws -> [HuaweiTLV] {
        try tlv.allValues(for: tag).map { try HuaweiTLV.parse($0) }
    }

    static func iso(_ unixSeconds: Int) -> String {
        ISO8601DateFormatter().string(from: Date(timeIntervalSince1970: TimeInterval(unixSeconds)))
    }
}

/// Accumulates sampled values while keeping the JSON output compact: only the keys that were
/// present in a sample are emitted.
public struct HuaweiDataSamples {
    public private(set) var values: [String: [Any]] = [:]

    public init() {}

    public mutating func append(_ key: String, _ value: Any) {
        values[key, default: []].append(value)
    }

    public var isEmpty: Bool { values.isEmpty }
}

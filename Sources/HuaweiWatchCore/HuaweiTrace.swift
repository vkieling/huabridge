import Foundation

/// Opt-in (HUAWEI_FIT_TRACE=1) redacted wire trace on stderr: service/command, TLV tag/length
/// pairs, and for JSON-bearing tags only the key names and value types. Never prints values.
public enum HuaweiTrace {
    public static let enabled = ProcessInfo.processInfo.environment["HUAWEI_FIT_TRACE"] == "1"

    public static func log(_ direction: String, _ service: UInt8, _ command: UInt8, _ payload: Data) {
        guard enabled else { return }
        var line = String(format: "[trace] %@ %02x/%02x len=%d", direction, service, command, payload.count)
        guard let tlv = try? HuaweiTLV.parse(payload) else {
            fputs(line + " (not TLV)\n", stderr)
            return
        }
        let fields = tlv.values.map { field -> String in
            var text = String(format: "%02x:%d", field.tag, field.value.count)
            if let shape = jsonShape(field.value) { text += " json" + shape }
            else if service == 0x01 && command == 0x28 && field.tag == 0x03 && field.value.count == 8 {
                // HiChain request ID: a millisecond timestamp, not secret. Needed for correlation.
                text += "=" + field.value.map { String(format: "%02x", $0) }.joined()
            }
            else if field.value.count == 1 && [0x02, 0x04, 0x7f].contains(field.tag) && service == 0x01 {
                // Small framing/status bytes (e.g. HiChain type, negotiation auth type) are not secret.
                text += String(format: "=%02x", field.value[0])
            }
            return text
        }
        line += " tlv[" + fields.joined(separator: ", ") + "]"
        fputs(line + "\n", stderr)
    }

    private static func jsonShape(_ data: Data) -> String? {
        guard let first = data.first, first == UInt8(ascii: "{") else { return nil }
        var data = data
        let hadNUL = data.last == 0x00
        while data.last == 0x00 { data.removeLast() }
        guard let object = try? JSONSerialization.jsonObject(with: data) else {
            let prefix = String(decoding: data.prefix(12), as: UTF8.self).filter { "{}[]\":,".contains($0) || $0.isLetter }
            return "(INVALID; starts '\(prefix)…', last byte 0x\(String(format: "%02x", data.last ?? 0)))"
        }
        return describe(object, depth: 0) + (hadNUL ? "+NUL" : "")
    }

    private static func describe(_ value: Any, depth: Int) -> String {
        if let dict = value as? [String: Any] {
            guard depth < 3 else { return "{…}" }
            let inner = dict.keys.sorted().map { key -> String in
                let child = dict[key]!
                if key == "message" || key == "errorCode" || key == "operationCode" || key == "step",
                   let number = child as? NSNumber {
                    return "\(key)=\(number)"
                }
                return "\(key):\(describe(child, depth: depth + 1))"
            }
            return "{" + inner.joined(separator: ",") + "}"
        }
        if value is String { return "s" }
        if value is NSNumber { return "n" }
        if value is [Any] { return "[]" }
        return "?"
    }
}

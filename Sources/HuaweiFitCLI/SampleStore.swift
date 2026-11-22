import Foundation

/// Writes fetched data below a single run directory so every sample set is self-contained:
/// `<root>/<YYYYMMDD-HHmmss>/<area>.json` plus `<root>/.../raw/*.bin`.
/// Health data is personal; the default root is git-ignored.
struct SampleStore {
    struct StorageError: Error, LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    let root: URL

    init(root: String) throws {
        self.root = URL(fileURLWithPath: root, isDirectory: true)
        try FileManager.default.createDirectory(at: self.root, withIntermediateDirectories: true)
    }

    func makeRunDirectory(date: Date = Date()) throws -> URL {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.dateFormat = "yyyyMMdd-HHmmss"
        var directory = root.appendingPathComponent(formatter.string(from: date), isDirectory: true)
        var suffix = 2
        while FileManager.default.fileExists(atPath: directory.path) {
            directory = root.appendingPathComponent("\(formatter.string(from: date))-\(suffix)", isDirectory: true)
            suffix += 1
        }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory
    }

    static func write(_ output: [String: Any], to directory: URL) throws {
        for (area, value) in output where area != "meta" {
            guard JSONSerialization.isValidJSONObject(value) else {
                throw StorageError(message: "\(area) produced a value that is not JSON-encodable")
            }
            let data = try JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])
            try data.write(to: directory.appendingPathComponent("\(area).json"), options: .atomic)
        }
        if let meta = output["meta"] {
            let data = try JSONSerialization.data(withJSONObject: meta, options: [.prettyPrinted, .sortedKeys])
            try data.write(to: directory.appendingPathComponent("meta.json"), options: .atomic)
        }
    }

    /// Compact terminal summary: no identifiers, only shapes and counts.
    static func summary(_ output: [String: Any]) -> String {
        var lines: [String] = []
        for area in output.keys.sorted() where area != "meta" {
            guard let value = output[area] as? [String: Any] else { continue }
            if let error = value["error"] as? String {
                lines.append("  \(area): error — \(error)")
                continue
            }
            var parts: [String] = []
            for key in value.keys.sorted() where !key.hasSuffix("ISO") {
                switch value[key] {
                case let array as [Any]:
                    parts.append("\(key)=\(array.count)")
                case let number as Int:
                    parts.append("\(key)=\(number)")
                case let flag as Bool:
                    if flag { parts.append("\(key)=true") }
                case let nested as [String: Any] where key == "areas":
                    let supported = nested.filter { ($0.value as? [String: Any])?["supported"] as? Bool == true }
                    parts.append("areas=\(supported.keys.sorted().joined(separator: ","))")
                case let nested as [String: Any]:
                    parts.append("\(key)={\(nested.keys.sorted().joined(separator: ","))}")
                default:
                    break
                }
            }
            lines.append("  \(area): \(parts.joined(separator: " "))")
        }
        return lines.joined(separator: "\n")
    }
}

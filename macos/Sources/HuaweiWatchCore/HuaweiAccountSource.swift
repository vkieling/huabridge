import Foundation

public enum HuaweiAccountSourceError: Error, LocalizedError, Equatable {
    case notConfigured
    case invalidValue(source: String)

    public var errorDescription: String? {
        switch self {
        case .notConfigured:
            return "No Huawei user ID found. Set HUAWEI_USER_ID in the environment or in a .env file in the current directory (or a parent)."
        case .invalidValue(let source):
            return "HUAWEI_USER_ID from \(source) is not 1–64 ASCII decimal digits; no watch command was sent."
        }
    }
}

/// The Huawei user ID comes from `HUAWEI_USER_ID`: the process environment first, otherwise the
/// nearest `.env` walking up from the current directory. The value is never printed unmasked.
public enum HuaweiAccountSource {
    public static let key = "HUAWEI_USER_ID"

    public struct Resolved: Equatable {
        public let accountID: String
        /// "environment" or the `.env` path it was read from.
        public let source: String
    }

    public static func resolve(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        startDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
    ) throws -> Resolved {
        if let value = environment[key], !value.isEmpty {
            return try validated(value, source: "environment")
        }
        var directory = startDirectory.standardizedFileURL
        while true {
            let candidate = directory.appendingPathComponent(".env")
            if let contents = try? String(contentsOf: candidate, encoding: .utf8),
               let value = value(in: contents) {
                return try validated(value, source: candidate.path)
            }
            let parent = directory.deletingLastPathComponent()
            if parent.path == directory.path { break }
            directory = parent
        }
        throw HuaweiAccountSourceError.notConfigured
    }

    /// Minimal dotenv reading: `KEY=value` or `export KEY=value`, optional matching quotes,
    /// `#` comment lines and trailing ` #` comments ignored. Other lines are skipped.
    public static func value(in contents: String) -> String? {
        for rawLine in contents.split(whereSeparator: \.isNewline) {
            var line = rawLine.trimmingCharacters(in: .whitespaces)
            guard !line.isEmpty, !line.hasPrefix("#") else { continue }
            if line.hasPrefix("export ") { line = String(line.dropFirst(7)).trimmingCharacters(in: .whitespaces) }
            guard let equals = line.firstIndex(of: "=") else { continue }
            guard line[..<equals].trimmingCharacters(in: .whitespaces) == key else { continue }
            var value = line[line.index(after: equals)...].trimmingCharacters(in: .whitespaces)
            if let quote = value.first, quote == "\"" || quote == "'", value.count >= 2, value.last == quote {
                value = String(value.dropFirst().dropLast())
            } else if let comment = value.range(of: " #") {
                value = value[..<comment.lowerBound].trimmingCharacters(in: .whitespaces)
            }
            return value
        }
        return nil
    }

    private static func validated(_ value: String, source: String) throws -> Resolved {
        guard HuaweiAccountID.isValid(value) else { throw HuaweiAccountSourceError.invalidValue(source: source) }
        return Resolved(accountID: value, source: source)
    }
}

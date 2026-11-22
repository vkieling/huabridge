import Foundation

/// Credentials on disk instead of Keychain, so rebuilding the ad-hoc-signed app never prompts.
/// The file is a JSON map of `slot[:deviceAddress]` to base64-encoded record data and is written
/// with mode 0600 inside a 0700 directory. Override the location with
/// `HUAWEI_CREDENTIALS_FILE`; the default is `~/.config/huawei-fit/credentials.json`.
public struct FileHuaweiCredentialStore: HuaweiCredentialStore {
    public let url: URL

    public static var defaultURL: URL {
        if let override = ProcessInfo.processInfo.environment["HUAWEI_CREDENTIALS_FILE"], !override.isEmpty {
            return URL(fileURLWithPath: (override as NSString).expandingTildeInPath)
        }
        return FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent(".config/huawei-fit/credentials.json")
    }

    public init(url: URL = FileHuaweiCredentialStore.defaultURL) {
        self.url = url
    }

    private func key(_ slot: HuaweiCredentialSlot, deviceAddress: String?) -> String {
        guard let deviceAddress, !deviceAddress.isEmpty else { return slot.rawValue }
        return "\(slot.rawValue):\(deviceAddress.uppercased())"
    }

    private func load() throws -> [String: String] {
        guard FileManager.default.fileExists(atPath: url.path) else { return [:] }
        let data = try Data(contentsOf: url)
        guard !data.isEmpty else { return [:] }
        guard let object = try JSONSerialization.jsonObject(with: data) as? [String: String] else {
            throw HuaweiCredentialStoreError.invalidFile
        }
        return object
    }

    private func save(_ object: [String: String]) throws {
        let directory = url.deletingLastPathComponent()
        try FileManager.default.createDirectory(
            at: directory,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )
        let data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        try data.write(to: url, options: [.atomic])
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    }

    public func read(_ slot: HuaweiCredentialSlot, deviceAddress: String? = nil) throws -> Data? {
        guard let encoded = try load()[key(slot, deviceAddress: deviceAddress)] else { return nil }
        guard let data = Data(base64Encoded: encoded) else { throw HuaweiCredentialStoreError.invalidFile }
        return data
    }

    public func write(_ value: Data, to slot: HuaweiCredentialSlot, deviceAddress: String? = nil) throws {
        var object = try load()
        object[key(slot, deviceAddress: deviceAddress)] = value.base64EncodedString()
        try save(object)
    }

    public func delete(_ slot: HuaweiCredentialSlot, deviceAddress: String? = nil) throws {
        var object = try load()
        guard object.removeValue(forKey: key(slot, deviceAddress: deviceAddress)) != nil else { return }
        try save(object)
    }

    /// Slot names present for a device (no values).
    public func presentSlots(deviceAddress: String?) throws -> [String] {
        let object = try load()
        return HuaweiCredentialSlot.allCases
            .filter { object[key($0, deviceAddress: deviceAddress)] != nil }
            .map(\.rawValue)
    }
}

public enum HuaweiCredentialMigration {
    public enum Result: Equatable {
        case migrated([String])
        case nothingToMigrate
    }

    /// Copies the slots that exist in `source` (Keychain) into `destination` (file), then removes
    /// them from the source. The copy happens before any delete, so an interrupted migration
    /// leaves the Keychain records intact.
    @discardableResult
    public static func migrate(
        deviceAddress: String,
        from source: HuaweiCredentialStore,
        to destination: FileHuaweiCredentialStore,
        slots: [HuaweiCredentialSlot] = HuaweiCredentialSlot.allCases
    ) throws -> Result {
        var migrated: [String] = []
        for slot in slots {
            guard let value = try source.read(slot, deviceAddress: deviceAddress) else { continue }
            try destination.write(value, to: slot, deviceAddress: deviceAddress)
            migrated.append(slot.rawValue)
        }
        guard !migrated.isEmpty else { return .nothingToMigrate }
        for slot in slots {
            guard migrated.contains(slot.rawValue) else { continue }
            try? source.delete(slot, deviceAddress: deviceAddress)
        }
        return .migrated(migrated)
    }
}

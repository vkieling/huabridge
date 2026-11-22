import Foundation
@testable import HuaweiWatchCore

// Credential-file fixtures: the Swift-only FileHuaweiCredentialStore JSON format with all three
// per-device slots, its decoded records, and the Keychain-to-file migration result.
// Sources: FileCredentialStoreTests.swift; HuaweiFileCredentialStore.swift, HuaweiCredentials.swift.

enum CredentialFixtures {
    static func documents() throws -> [FixtureSuite] {
        try [fileStore()]
    }

    private static func fileStore() throws -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CredentialFixtures.swift"
        var cases: [FixtureCase] = []
        let address = "AA:BB:CC:DD:EE:FF"
        let accountID = "12345678901234567890"

        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("huawei-fixtures-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.removeItem(at: directory)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = FileHuaweiCredentialStore(url: directory.appendingPathComponent("credentials.json"))
        let lifecycle = HuaweiCredentialLifecycle(store: store)
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0x11, 0x22, 0x33]),
            androidIDBytes: Data(repeating: 0x44, count: 16)
        )
        let mode = HuaweiStoredAuthenticationMode(path: .hiChain, supportType: 0x01, authenticationMode: 0x02)
        let verifiedCredential = Data(repeating: 0x5a, count: 32)
        let pendingCredential = Data(repeating: 0xa5, count: 32)

        try store.saveClientIdentity(identity, deviceAddress: address)
        try lifecycle.beginRegistration(
            credential: verifiedCredential, accountID: accountID, deviceAddress: address, authenticationMode: mode
        )
        _ = try lifecycle.promotePending(
            accountID: accountID, deviceAddress: address, evidence: .classicHiChainBindProofsVerified
        )
        // A verified credential and a pending credential normally exclude each other for the same
        // device. Build the pending record on a scratch store so one synthetic file can still show
        // all three slot layouts.
        let scratchStore = InMemoryHuaweiCredentialStore()
        try HuaweiCredentialLifecycle(store: scratchStore).beginRegistration(
            credential: pendingCredential, accountID: accountID, deviceAddress: address, authenticationMode: mode
        )
        guard let pendingRecord = try scratchStore.read(.pendingAuthCredential, deviceAddress: address) else {
            throw HuaweiCredentialStoreError.invalidFile
        }
        try store.write(pendingRecord, to: .pendingAuthCredential, deviceAddress: address)

        let fileData = try Data(contentsOf: store.url)
        let fileObject = try JSONSerialization.jsonObject(with: fileData) as? [String: String] ?? [:]
        let fileAttributes = try FileManager.default.attributesOfItem(atPath: store.url.path)
        let directoryAttributes = try FileManager.default.attributesOfItem(atPath: directory.path)

        func decodeRecord(_ slot: HuaweiCredentialSlot) throws -> [String: Any] {
            guard let data = try store.read(slot, deviceAddress: address),
                  let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                return [:]
            }
            var record: [String: Any] = [:]
            if let version = object["version"] as? Int { record["version"] = version }
            if let fingerprint = object["accountFingerprint"] as? String { record["accountFingerprint"] = fingerprint }
            if let base64 = object["credential"] as? String, let credential = Data(base64Encoded: base64) {
                record["credentialHex"] = FixtureJSON.hex(credential)
            }
            if let mode = object["authenticationMode"] as? [String: Any] {
                var stored: [String: Any] = [:]
                if let path = mode["path"] as? String { stored["path"] = path }
                if let support = mode["supportType"] as? Int { stored["supportType"] = support }
                if let authMode = mode["authenticationMode"] as? Int { stored["authenticationMode"] = authMode }
                record["authenticationMode"] = stored
            }
            return record
        }

        let identityData = try store.read(.clientIdentity, deviceAddress: address) ?? Data()
        let identityObject = try JSONSerialization.jsonObject(with: identityData) as? [String: Any] ?? [:]
        cases.append(FixtureCase(
            name: "file-with-all-three-slots",
            source: "FileCredentialStoreTests.testRoundTripAndFilePermissions; FileHuaweiCredentialStore.swift",
            input: [
                "deviceAddress": address,
                "accountID": accountID,
                "clientIdentity": [
                    "syntheticAddress": identity.syntheticAddress,
                    "serial": identity.serial,
                    "androidID": identity.androidID,
                ],
                "verifiedCredentialHex": FixtureJSON.hex(verifiedCredential),
                "pendingCredentialHex": FixtureJSON.hex(pendingCredential),
                "authenticationMode": [
                    "path": mode.path.rawValue,
                    "supportType": Int(mode.supportType),
                    "authenticationMode": Int(mode.authenticationMode),
                ],
            ],
            expected: [
                "fileKeys": fileObject.keys.sorted(),
                "fileSlotCount": fileObject.count,
                "fileValueKind": "base64-record",
                "filePermissions": Int((fileAttributes[.posixPermissions] as? NSNumber)?.intValue ?? 0),
                "directoryPermissions": Int((directoryAttributes[.posixPermissions] as? NSNumber)?.intValue ?? 0),
                "presentSlots": try store.presentSlots(deviceAddress: address),
                "records": [
                    "clientIdentity": [
                        "syntheticAddress": identityObject["syntheticAddress"] ?? "",
                        "serial": identityObject["serial"] ?? "",
                        "androidID": identityObject["androidID"] ?? "",
                    ],
                    "persistent-auth-credential": try decodeRecord(.persistentAuthCredential),
                    "pending-auth-credential": try decodeRecord(.pendingAuthCredential),
                ],
                "verifiedCredentialHex": FixtureJSON.hex(
                    try lifecycle.verifiedCredential(accountID: accountID, deviceAddress: address) ?? Data()
                ),
                "pendingCredentialHex": FixtureJSON.hex(
                    try lifecycle.pendingCredential(accountID: accountID, deviceAddress: address) ?? Data()
                ),
            ]
        ))

        // Migration: copy both existing slots, then remove them from the source.
        let migrationDirectory = FileManager.default.temporaryDirectory
            .appendingPathComponent("huawei-fixtures-migrate-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.removeItem(at: migrationDirectory)
        defer { try? FileManager.default.removeItem(at: migrationDirectory) }
        let source = InMemoryHuaweiCredentialStore()
        try source.write(Data("synthetic-token".utf8), to: .persistentAuthCredential, deviceAddress: address)
        try source.write(Data("synthetic-identity".utf8), to: .clientIdentity, deviceAddress: address)
        let destination = FileHuaweiCredentialStore(
            url: migrationDirectory.appendingPathComponent("credentials.json")
        )
        let result = try HuaweiCredentialMigration.migrate(
            deviceAddress: address, from: source, to: destination
        )
        var migratedSlots: [String] = []
        if case .migrated(let slots) = result { migratedSlots = slots }
        var sourceSlots: [String] = []
        for slot in HuaweiCredentialSlot.allCases {
            if (try? source.read(slot, deviceAddress: address)) ?? nil != nil {
                sourceSlots.append(slot.rawValue)
            }
        }
        cases.append(FixtureCase(
            name: "migration-copies-then-removes-source",
            source: "FileCredentialStoreTests.testMigrationCopiesThenRemovesSourceSlots",
            input: [
                "deviceAddress": address,
                "sourceSlots": [
                    "persistent-auth-credential": FixtureJSON.hex(Data("synthetic-token".utf8)),
                    "client-identity": FixtureJSON.hex(Data("synthetic-identity".utf8)),
                ],
            ],
            expected: [
                "migratedSlots": migratedSlots,
                "destinationSlots": try destination.presentSlots(deviceAddress: address),
                "sourceSlots": sourceSlots,
                "destinationPersistentHex": FixtureJSON.hex(
                    try destination.read(.persistentAuthCredential, deviceAddress: address) ?? Data()
                ),
            ]
        ))

        let emptyDirectory = FileManager.default.temporaryDirectory
            .appendingPathComponent("huawei-fixtures-empty-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.removeItem(at: emptyDirectory)
        defer { try? FileManager.default.removeItem(at: emptyDirectory) }
        let emptyDestination = FileHuaweiCredentialStore(
            url: emptyDirectory.appendingPathComponent("credentials.json")
        )
        let emptyResult = try HuaweiCredentialMigration.migrate(
            deviceAddress: address, from: InMemoryHuaweiCredentialStore(), to: emptyDestination
        )
        cases.append(FixtureCase(
            name: "migration-with-nothing-to-copy",
            source: "FileCredentialStoreTests.testMigrationWithNothingToCopyDoesNotTouchDestination",
            input: ["deviceAddress": address],
            expected: [
                "result": emptyResult == .nothingToMigrate ? "nothingToMigrate" : "migrated",
                "fileExists": FileManager.default.fileExists(atPath: emptyDestination.url.path),
            ]
        ))

        let invalidDirectory = FileManager.default.temporaryDirectory
            .appendingPathComponent("huawei-fixtures-invalid-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.removeItem(at: invalidDirectory)
        defer { try? FileManager.default.removeItem(at: invalidDirectory) }
        try FileManager.default.createDirectory(at: invalidDirectory, withIntermediateDirectories: true)
        let invalidURL = invalidDirectory.appendingPathComponent("credentials.json")
        try Data("not-json".utf8).write(to: invalidURL)
        let invalidStore = FileHuaweiCredentialStore(url: invalidURL)
        let invalidAttempt = fixtureAttempt {
            try invalidStore.read(.persistentAuthCredential, deviceAddress: address)
        }
        cases.append(FixtureCase(
            name: "non-json-file-throws-foundation-error",
            source: "FileHuaweiCredentialStore.load JSONSerialization error",
            input: ["fileContentsHex": FixtureJSON.hex(Data("not-json".utf8))],
            expected: invalidAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["valueHex": ""]
        ))

        let wrongShapeURL = invalidDirectory.appendingPathComponent("credentials-array.json")
        try Data("[]".utf8).write(to: wrongShapeURL)
        let wrongShapeStore = FileHuaweiCredentialStore(url: wrongShapeURL)
        let wrongShapeAttempt = fixtureAttempt {
            try wrongShapeStore.read(.persistentAuthCredential, deviceAddress: address)
        }
        cases.append(FixtureCase(
            name: "json-with-wrong-root-shape-is-invalid-file",
            source: "HuaweiCredentialStoreError.invalidFile",
            input: ["fileContentsHex": FixtureJSON.hex(Data("[]".utf8))],
            expected: wrongShapeAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["valueHex": ""]
        ))

        return FixtureSuite(group: "credentials", name: "file-store", generatedBy: generatedBy, cases: cases)
    }
}

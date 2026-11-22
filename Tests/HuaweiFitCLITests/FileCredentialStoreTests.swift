import Foundation
import XCTest
@testable import HuaweiWatchCore

private final class InMemoryCredentialStore: HuaweiCredentialStore {
    var values: [String: Data] = [:]
    private func key(_ slot: HuaweiCredentialSlot, _ address: String?) -> String {
        "\(slot.rawValue):\(address ?? "")"
    }
    func read(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws -> Data? {
        values[key(slot, deviceAddress)]
    }
    func write(_ value: Data, to slot: HuaweiCredentialSlot, deviceAddress: String?) throws {
        values[key(slot, deviceAddress)] = value
    }
    func delete(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws {
        values.removeValue(forKey: key(slot, deviceAddress))
    }
}

final class FileCredentialStoreTests: XCTestCase {
    private func temporaryStore() -> FileHuaweiCredentialStore {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        return FileHuaweiCredentialStore(url: directory.appendingPathComponent("credentials.json"))
    }

    func testRoundTripAndFilePermissions() throws {
        let store = temporaryStore()
        let address = "AA:BB:CC:DD:EE:FF"
        XCTAssertNil(try store.read(.persistentAuthCredential, deviceAddress: address))
        try store.write(Data([1, 2, 3]), to: .persistentAuthCredential, deviceAddress: address)
        XCTAssertEqual(try store.read(.persistentAuthCredential, deviceAddress: address), Data([1, 2, 3]))
        XCTAssertEqual(try store.presentSlots(deviceAddress: address), ["persistent-auth-credential"])

        let attributes = try FileManager.default.attributesOfItem(atPath: store.url.path)
        XCTAssertEqual((attributes[.posixPermissions] as? NSNumber)?.intValue, 0o600)

        try store.delete(.persistentAuthCredential, deviceAddress: address)
        XCTAssertNil(try store.read(.persistentAuthCredential, deviceAddress: address))
    }

    func testMigrationCopiesThenRemovesSourceSlots() throws {
        let source = InMemoryCredentialStore()
        let destination = temporaryStore()
        let address = "AA:BB:CC:DD:EE:FF"
        try source.write(Data("token".utf8), to: .persistentAuthCredential, deviceAddress: address)
        try source.write(Data("identity".utf8), to: .clientIdentity, deviceAddress: address)

        let result = try HuaweiCredentialMigration.migrate(
            deviceAddress: address, from: source, to: destination
        )
        XCTAssertEqual(result, .migrated(["client-identity", "persistent-auth-credential"]))
        XCTAssertEqual(try destination.read(.persistentAuthCredential, deviceAddress: address), Data("token".utf8))
        XCTAssertNil(try source.read(.persistentAuthCredential, deviceAddress: address))
        XCTAssertNil(try source.read(.clientIdentity, deviceAddress: address))
    }

    func testMigrationWithNothingToCopyDoesNotTouchDestination() throws {
        let destination = temporaryStore()
        let result = try HuaweiCredentialMigration.migrate(
            deviceAddress: "AA:BB:CC:DD:EE:FF", from: InMemoryCredentialStore(), to: destination
        )
        XCTAssertEqual(result, .nothingToMigrate)
        XCTAssertFalse(FileManager.default.fileExists(atPath: destination.url.path))
    }
}

import Foundation
import Security
import CryptoKit

struct HuaweiClientIdentity: Codable, Equatable {
    let syntheticAddress: String
    let serial: String
    let androidID: String

    static func generate() throws -> HuaweiClientIdentity {
        try make(addressSuffix: HuaweiSecureRandom.bytes(count: 3), androidIDBytes: HuaweiSecureRandom.bytes(count: 16))
    }

    static func make(addressSuffix: Data, androidIDBytes: Data) throws -> HuaweiClientIdentity {
        guard addressSuffix.count == 3, androidIDBytes.count == 16 else {
            throw HuaweiCredentialStoreError.invalidClientIdentity
        }
        let suffix = addressSuffix.map { String(format: "%02X", $0) }
        let address = "FF:FF:FF:" + suffix.joined(separator: ":")
        let serial = suffix.joined()
        let androidID = androidIDBytes.map { String(format: "%02X", $0) }.joined()
        return HuaweiClientIdentity(syntheticAddress: address, serial: serial, androidID: androidID)
    }

    var securityNegotiationUUID: Data { Data(androidID.utf8) }
    var bondAddress: Data { Data(syntheticAddress.utf8) }
    var bondSerial: Data { Data(serial.utf8) }

    func validate() throws {
        let addressBytes = Array(syntheticAddress.utf8)
        let serialBytes = Array(serial.utf8)
        let androidBytes = Array(androidID.utf8)
        let expectedPrefix = Array("FF:FF:FF:".utf8)
        guard addressBytes.count == 17,
              Array(addressBytes.prefix(expectedPrefix.count)) == expectedPrefix,
              serialBytes.count == 6,
              androidBytes.count == 32,
              (serialBytes + androidBytes).allSatisfy({
                  (0x30...0x39).contains($0) || (0x41...0x46).contains($0)
              }),
              serial == String(syntheticAddress.suffix(8).filter { $0 != ":" }) else {
            throw HuaweiCredentialStoreError.invalidClientIdentity
        }
    }
}

enum HuaweiCredentialSlot: String, CaseIterable {
    case clientIdentity = "client-identity"
    case persistentAuthCredential = "persistent-auth-credential"
    case pendingAuthCredential = "pending-auth-credential"
    case peerAuthIdentity = "peer-auth-identity"
}

enum HuaweiCredentialLifecycleError: Error, LocalizedError, Equatable {
    case accountMismatch
    case credentialAlreadyVerified
    case authenticationModeUnavailable
    case credentialModeMismatch
    case promotionEvidenceDoesNotMatchMode
    case pendingCredentialExists
    case noPendingCredential
    case invalidCredentialRecord

    var errorDescription: String? {
        switch self {
        case .accountMismatch: return "The stored Huawei credential belongs to a different configured account; reconnect stopped."
        case .credentialAlreadyVerified: return "A verified Huawei credential already exists; use reconnect instead of starting another bind."
        case .authenticationModeUnavailable: return "The verified Huawei credential has no recorded authentication mode; reconnect stopped."
        case .credentialModeMismatch: return "The watch selected a different Huawei authentication mode than the stored credential; reconnect stopped."
        case .promotionEvidenceDoesNotMatchMode: return "The evidence cannot promote a credential registered through this authentication mode."
        case .pendingCredentialExists: return "An interrupted Huawei credential registration is pending; no new bind was started."
        case .noPendingCredential: return "There is no matching pending Huawei credential to promote."
        case .invalidCredentialRecord: return "A stored Huawei credential record is malformed; no pairing action was attempted."
        }
    }
}

enum HuaweiCredentialPromotionEvidence: Equatable {
    /// The classic shared-HiChain bind exchange completed after both peer proofs were verified.
    case classicHiChainBindProofsVerified
}

struct HuaweiStoredAuthenticationMode: Codable, Equatable {
    let path: HuaweiAuthenticationPath
    let supportType: UInt8
    let authenticationMode: UInt8
}

private struct HuaweiCredentialRecord: Codable {
    let version: Int
    let accountFingerprint: String
    let credential: Data
    let authenticationMode: HuaweiStoredAuthenticationMode?
}

/// Account-scoped credential lifecycle over the injected store. Verified credentials are never
/// overwritten at bind start; a pending record survives interruptions until explicitly promoted.
struct HuaweiCredentialLifecycle {
    private let store: HuaweiCredentialStore

    init(store: HuaweiCredentialStore) {
        self.store = store
    }

    func verifiedCredential(accountID: String, deviceAddress: String) throws -> Data? {
        guard let encoded = try store.read(.persistentAuthCredential, deviceAddress: deviceAddress) else {
            return nil
        }
        let record = try decode(encoded)
        guard record.accountFingerprint == (try Self.fingerprint(accountID: accountID)) else {
            throw HuaweiCredentialLifecycleError.accountMismatch
        }
        return record.credential
    }

    func beginRegistration(
        credential: Data,
        accountID: String,
        deviceAddress: String,
        authenticationMode: HuaweiStoredAuthenticationMode? = nil
    ) throws {
        guard !credential.isEmpty else { throw HuaweiCredentialLifecycleError.invalidCredentialRecord }
        let fingerprint = try Self.fingerprint(accountID: accountID)
        if let encodedVerified = try store.read(.persistentAuthCredential, deviceAddress: deviceAddress) {
            let verified = try decode(encodedVerified)
            guard verified.accountFingerprint == fingerprint else {
                throw HuaweiCredentialLifecycleError.accountMismatch
            }
            throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
        }
        if try store.read(.pendingAuthCredential, deviceAddress: deviceAddress) != nil {
            throw HuaweiCredentialLifecycleError.pendingCredentialExists
        }
        let record = HuaweiCredentialRecord(
            version: 1,
            accountFingerprint: fingerprint,
            credential: credential,
            authenticationMode: authenticationMode
        )
        try store.write(try JSONEncoder().encode(record), to: .pendingAuthCredential, deviceAddress: deviceAddress)
    }

    func replacePending(credential: Data, accountID: String, deviceAddress: String) throws {
        guard !credential.isEmpty,
              let encoded = try store.read(.pendingAuthCredential, deviceAddress: deviceAddress) else {
            throw HuaweiCredentialLifecycleError.noPendingCredential
        }
        let record = try decode(encoded)
        guard record.accountFingerprint == (try Self.fingerprint(accountID: accountID)) else {
            throw HuaweiCredentialLifecycleError.accountMismatch
        }
        let updated = HuaweiCredentialRecord(
            version: record.version,
            accountFingerprint: record.accountFingerprint,
            credential: credential,
            authenticationMode: record.authenticationMode
        )
        try store.write(try JSONEncoder().encode(updated), to: .pendingAuthCredential, deviceAddress: deviceAddress)
    }

    func promotePending(
        accountID: String,
        deviceAddress: String,
        evidence: HuaweiCredentialPromotionEvidence
    ) throws -> Data {
        _ = evidence
        guard let encoded = try store.read(.pendingAuthCredential, deviceAddress: deviceAddress) else {
            throw HuaweiCredentialLifecycleError.noPendingCredential
        }
        let record = try decode(encoded)
        guard record.accountFingerprint == (try Self.fingerprint(accountID: accountID)) else {
            throw HuaweiCredentialLifecycleError.accountMismatch
        }
        guard record.authenticationMode?.path == .hiChain else {
            throw HuaweiCredentialLifecycleError.promotionEvidenceDoesNotMatchMode
        }
        if let encodedVerified = try store.read(.persistentAuthCredential, deviceAddress: deviceAddress) {
            let verified = try decode(encodedVerified)
            guard verified.accountFingerprint == record.accountFingerprint else {
                throw HuaweiCredentialLifecycleError.accountMismatch
            }
            throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
        }
        try store.write(encoded, to: .persistentAuthCredential, deviceAddress: deviceAddress)
        try store.delete(.pendingAuthCredential, deviceAddress: deviceAddress)
        return record.credential
    }

    func pendingCredential(accountID: String, deviceAddress: String) throws -> Data? {
        guard let encoded = try store.read(.pendingAuthCredential, deviceAddress: deviceAddress) else {
            return nil
        }
        let record = try decode(encoded)
        guard record.accountFingerprint == (try Self.fingerprint(accountID: accountID)) else {
            throw HuaweiCredentialLifecycleError.accountMismatch
        }
        return record.credential
    }

    func pendingAuthenticationMode(accountID: String, deviceAddress: String) throws -> HuaweiStoredAuthenticationMode? {
        guard let encoded = try store.read(.pendingAuthCredential, deviceAddress: deviceAddress) else {
            return nil
        }
        let record = try decode(encoded)
        guard record.accountFingerprint == (try Self.fingerprint(accountID: accountID)) else {
            throw HuaweiCredentialLifecycleError.accountMismatch
        }
        return record.authenticationMode
    }

    func verifiedAuthenticationMode(accountID: String, deviceAddress: String) throws -> HuaweiStoredAuthenticationMode? {
        guard let encoded = try store.read(.persistentAuthCredential, deviceAddress: deviceAddress) else {
            return nil
        }
        let record = try decode(encoded)
        guard record.accountFingerprint == (try Self.fingerprint(accountID: accountID)) else {
            throw HuaweiCredentialLifecycleError.accountMismatch
        }
        return record.authenticationMode
    }

    private func decode(_ data: Data) throws -> HuaweiCredentialRecord {
        guard let record = try? JSONDecoder().decode(HuaweiCredentialRecord.self, from: data),
              record.version == 1,
              !record.accountFingerprint.isEmpty,
              !record.credential.isEmpty else {
            throw HuaweiCredentialLifecycleError.invalidCredentialRecord
        }
        return record
    }

    private static func fingerprint(accountID: String) throws -> String {
        guard HuaweiAccountID.isValid(accountID) else { throw HuaweiAccountCommandError.invalidAccountID }
        return SHA256.hash(data: Data(accountID.utf8)).map { String(format: "%02x", $0) }.joined()
    }
}

protocol HuaweiCredentialStore {
    func read(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws -> Data?
    func write(_ value: Data, to slot: HuaweiCredentialSlot, deviceAddress: String?) throws
    func delete(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws
}

enum HuaweiCredentialStoreError: Error, LocalizedError, Equatable {
    case keychain(operation: String, status: OSStatus)
    case missingDeviceAddress
    case invalidDeviceAddress
    case invalidClientIdentity

    var errorDescription: String? {
        switch self {
        case .keychain(let operation, let status):
            return String(format: "macOS Keychain %@ failed (status %d).", operation, status)
        case .missingDeviceAddress: return "A Bluetooth device address is required for this credential."
        case .invalidDeviceAddress: return "Bluetooth device address must contain 12 hexadecimal digits."
        case .invalidClientIdentity: return "The saved Huawei client identity is malformed; no pairing action was attempted."
        }
    }
}

struct KeychainHuaweiCredentialStore: HuaweiCredentialStore {
    static let service = "org.huawei-fit-cli.credentials"

    func read(_ slot: HuaweiCredentialSlot, deviceAddress: String? = nil) throws -> Data? {
        let account = try keychainAccount(for: slot, deviceAddress: deviceAddress)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else {
            throw HuaweiCredentialStoreError.keychain(operation: "read", status: status)
        }
        return data
    }

    func write(_ value: Data, to slot: HuaweiCredentialSlot, deviceAddress: String? = nil) throws {
        let account = try keychainAccount(for: slot, deviceAddress: deviceAddress)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: account,
        ]
        let attributes: [String: Any] = [
            kSecValueData as String: value,
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        let updateStatus = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if updateStatus == errSecSuccess { return }
        guard updateStatus == errSecItemNotFound else {
            throw HuaweiCredentialStoreError.keychain(operation: "update", status: updateStatus)
        }

        var addAttributes = query
        for (key, value) in attributes { addAttributes[key] = value }
        let addStatus = SecItemAdd(addAttributes as CFDictionary, nil)
        guard addStatus == errSecSuccess else {
            throw HuaweiCredentialStoreError.keychain(operation: "save", status: addStatus)
        }
    }

    func delete(_ slot: HuaweiCredentialSlot, deviceAddress: String? = nil) throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: try keychainAccount(for: slot, deviceAddress: deviceAddress),
        ]
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw HuaweiCredentialStoreError.keychain(operation: "delete", status: status)
        }
    }

    func clientIdentity(deviceAddress: String) throws -> HuaweiClientIdentity? {
        guard let data = try read(.clientIdentity, deviceAddress: deviceAddress) else { return nil }
        guard let identity = try? JSONDecoder().decode(HuaweiClientIdentity.self, from: data) else {
            throw HuaweiCredentialStoreError.invalidClientIdentity
        }
        try identity.validate()
        return identity
    }

    func saveClientIdentity(_ identity: HuaweiClientIdentity, deviceAddress: String) throws {
        try identity.validate()
        let data = try JSONEncoder().encode(identity)
        try write(data, to: .clientIdentity, deviceAddress: deviceAddress)
    }

    private func keychainAccount(for slot: HuaweiCredentialSlot, deviceAddress: String?) throws -> String {
        guard let deviceAddress else { throw HuaweiCredentialStoreError.missingDeviceAddress }
        let compact = deviceAddress
            .replacingOccurrences(of: ":", with: "")
            .replacingOccurrences(of: "-", with: "")
            .uppercased()
        let bytes = Array(compact.utf8)
        guard bytes.count == 12, bytes.allSatisfy({
            (0x30...0x39).contains($0) || (0x41...0x46).contains($0)
        }) else {
            throw HuaweiCredentialStoreError.invalidDeviceAddress
        }
        return "\(slot.rawValue):\(compact)"
    }
}

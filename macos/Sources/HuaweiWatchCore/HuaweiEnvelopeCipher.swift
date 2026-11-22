import Foundation

/// Encrypts/decrypts the Huawei transaction envelope (tags `7c` marker, `7d` IV, `7e` ciphertext).
/// Kept separate from the session classes so the pairing session and the data channel share the
/// same counter/IV behaviour.
public struct HuaweiEnvelopeCipher {
    public let key: Data
    public let encryptionMethod: UInt8
    public let supportType: UInt8
    public private(set) var counter: UInt32
    private let random: (Int) throws -> Data

    public init(
        key: Data,
        encryptionMethod: UInt8,
        supportType: UInt8,
        initialCounter: UInt32 = 0,
        random: @escaping (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) }
    ) throws {
        guard [16, 24, 32].contains(key.count) else { throw HuaweiTransactionCryptoError.invalidKeyLength }
        guard HuaweiEncryptionMethod(rawValue: encryptionMethod) != nil else {
            throw HuaweiTransactionCryptoError.unsupportedEncryptionMethod(encryptionMethod)
        }
        self.key = key
        self.encryptionMethod = encryptionMethod
        self.supportType = supportType
        self.counter = initialCounter
        self.random = random
    }

    private var cipherMethod: UInt8 {
        supportType == 0x04 ? HuaweiEncryptionMethod.aesGCM.rawValue : encryptionMethod
    }

    public mutating func seal(_ plaintext: Data) throws -> Data {
        let next = try HuaweiTransactionCrypto.nextIV(counter: counter, supportType: supportType, random: random)
        counter = next.nextCounter
        return try HuaweiTransactionCrypto.encryptEnvelope(
            plaintext: plaintext, key: key, method: cipherMethod, iv: next.iv
        )
    }

    public func open(_ payload: Data) throws -> Data {
        try HuaweiTransactionCrypto.decryptEnvelope(payload: payload, key: key, method: cipherMethod)
    }

    /// True when the payload carries the transaction-encryption marker (`7c 01 01`). Payloads that
    /// are themselves pushed raw (file data) are checked with this before decrypting.
    public static func isEncryptedEnvelope(_ payload: Data) -> Bool {
        payload.starts(with: [0x7c, 0x01, 0x01])
    }
}

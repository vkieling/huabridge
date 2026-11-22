import CommonCrypto
import CryptoKit
import Foundation

public enum HuaweiTransactionCryptoError: Error, LocalizedError, Equatable {
    case unsupportedEncryptionMethod(UInt8)
    case invalidKeyLength
    case invalidIVLength
    case malformedEnvelope(String)
    case cryptographicOperationFailed
    case invalidBluetoothAddress

    public var errorDescription: String? {
        switch self {
        case .unsupportedEncryptionMethod(let method):
            return String(format: "Unsupported Huawei encryption method 0x%02x.", method)
        case .invalidKeyLength: return "The Huawei encryption key has an invalid length."
        case .invalidIVLength: return "The Huawei encryption IV has an invalid length."
        case .malformedEnvelope(let reason): return "Malformed Huawei encrypted transaction: \(reason)"
        case .cryptographicOperationFailed: return "Huawei transaction encryption or authentication failed."
        case .invalidBluetoothAddress: return "A canonical 12-hex-digit Bluetooth address is required for this key derivation."
        }
    }
}

public enum HuaweiEncryptionMethod: UInt8 {
    case aesCBC = 0x00
    case aesGCM = 0x01
}

/// Transaction and bonding crypto matching Gadgetbridge's HuaweiCrypto/HuaweiTLV envelope.
/// All APIs are deterministic when the caller injects the IV; production IV generation uses
/// SecRandomCopyBytes through HuaweiSecureRandom.
public enum HuaweiTransactionCrypto {
    public static func encryptEnvelope(
        plaintext: Data,
        key: Data,
        method: UInt8,
        iv: Data
    ) throws -> Data {
        let ciphertext = try encrypt(plaintext, key: key, method: method, iv: iv)
        return HuaweiTLV.encode([
            (0x7c, Data([0x01])),
            (0x7d, iv),
            (0x7e, ciphertext),
        ])
    }

    public static func decryptEnvelope(payload: Data, key: Data, method: UInt8) throws -> Data {
        let fields: HuaweiTLV
        do {
            fields = try HuaweiTLV.parse(payload)
        } catch {
            throw HuaweiTransactionCryptoError.malformedEnvelope(error.localizedDescription)
        }
        guard let encrypted = try uniqueValue(0x7c, in: fields), encrypted == Data([0x01]) else {
            throw HuaweiTransactionCryptoError.malformedEnvelope("missing or unsupported encryption marker")
        }
        guard let iv = try uniqueValue(0x7d, in: fields),
              let ciphertext = try uniqueValue(0x7e, in: fields) else {
            throw HuaweiTransactionCryptoError.malformedEnvelope("missing IV or ciphertext")
        }
        return try decrypt(ciphertext, key: key, method: method, iv: iv)
    }

    public static func encrypt(_ plaintext: Data, key: Data, method: UInt8, iv: Data) throws -> Data {
        try crypt(plaintext, key: key, method: method, iv: iv, operation: CCOperation(kCCEncrypt))
    }

    public static func decrypt(_ ciphertext: Data, key: Data, method: UInt8, iv: Data) throws -> Data {
        try crypt(ciphertext, key: key, method: method, iv: iv, operation: CCOperation(kCCDecrypt))
    }

    public static func decryptPIN(ciphertext: Data, iv: Data, authVersion: UInt8, method: UInt8) throws -> Data {
        try validateAuthVersion(authVersion)
        return try decrypt(ciphertext, key: digestSecret(for: authVersion), method: method, iv: iv)
    }

    public static func nextIV(
        counter: UInt32,
        supportType: UInt8,
        random: (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) }
    ) throws -> (iv: Data, nextCounter: UInt32) {
        if supportType == 0x04 {
            let iv = try random(16)
            guard iv.count == 16 else { throw HuaweiTransactionCryptoError.invalidIVLength }
            return (iv, counter)
        }

        let next = counter == UInt32.max ? 1 : counter + 1
        var iv = try random(12)
        guard iv.count == 12 else { throw HuaweiTransactionCryptoError.invalidIVLength }
        var bigEndian = next.bigEndian
        let counterBytes = withUnsafeBytes(of: &bigEndian) { Data($0) }
        // Gadgetbridge's ByteBuffer writes the low 32 bits of the long after the 12-byte
        // random prefix, yielding [12 random bytes][4 counter bytes].
        iv.append(counterBytes)
        return (iv, next)
    }

    /// Gadgetbridge's legacy/Lite bond-key derivation. This is not a client identity and must
    /// remain stored in the per-device credential slot, never be regenerated on reconnect.
    public static func deriveBondEncryptionKey(authVersion: UInt8, bluetoothAddress: String) throws -> Data {
        try validateAuthVersion(authVersion)
        let compact = bluetoothAddress
            .replacingOccurrences(of: ":", with: "")
            .replacingOccurrences(of: "-", with: "")
            .uppercased()
        let addressBytes = Array(compact.utf8)
        guard addressBytes.count == 12,
              addressBytes.allSatisfy({
                  (0x30...0x39).contains($0) || (0x41...0x46).contains($0)
              }) else {
            throw HuaweiTransactionCryptoError.invalidBluetoothAddress
        }

        let secret1: [UInt8]
        let secret2: [UInt8]
        if authVersion == 0x01 {
            secret1 = [0x6f, 0x75, 0x6a, 0x79, 0x6d, 0x77, 0x71, 0x34, 0x63, 0x6c, 0x76, 0x39, 0x33, 0x37, 0x38, 0x79]
            secret2 = [0x62, 0x31, 0x30, 0x6a, 0x67, 0x66, 0x64, 0x39, 0x79, 0x37, 0x76, 0x73, 0x75, 0x64, 0x61, 0x39]
        } else {
            secret1 = [0x55, 0x53, 0x86, 0xfc, 0x63, 0x20, 0x07, 0xaa, 0x86, 0x49, 0x35, 0x22, 0xb8, 0x6a, 0xe2, 0x5c]
            secret2 = [0x33, 0x07, 0x9b, 0xc5, 0x7a, 0x88, 0x6d, 0x3c, 0xf5, 0x61, 0x37, 0x09, 0x6f, 0x22, 0x80, 0x00]
        }
        let mixed = Data(zip(secret1, secret2).map { UInt8(truncatingIfNeeded: (UInt16($0) << 4) ^ UInt16($1)) })
        let mixedHash = Data(SHA256.hash(data: mixed))
        let addressKey = Data((compact + "0000").utf8)
        let finalMixed = Data((0..<16).map { UInt8((mixedHash[$0] >> 6) ^ addressKey[$0]) })
        return Data(SHA256.hash(data: finalMixed).prefix(16))
    }

    public static func digestSecret(for authVersion: UInt8) throws -> Data {
        try validateAuthVersion(authVersion)
        switch authVersion {
        case 0x01, 0x04:
            return Data([0x70, 0xfb, 0x6c, 0x24, 0x03, 0x5f, 0xdb, 0x55, 0x2f, 0x38, 0x89, 0x8a, 0xee, 0xde, 0x3f, 0x69])
        case 0x02:
            return Data([0x93, 0xac, 0xde, 0xf7, 0x6a, 0xcb, 0x09, 0x85, 0x7d, 0xbf, 0xe5, 0x26, 0x1a, 0xab, 0xcd, 0x78])
        case 0x03:
            return Data([0x9c, 0x27, 0x63, 0xa9, 0xcc, 0xe1, 0x34, 0x76, 0x6d, 0xe3, 0xff, 0x61, 0x18, 0x20, 0x05, 0x53])
        default:
            throw HuaweiAuthenticationError.unsupportedAuthenticationVersion(authVersion)
        }
    }

    private static func crypt(
        _ input: Data,
        key: Data,
        method: UInt8,
        iv: Data,
        operation: CCOperation
    ) throws -> Data {
        guard let encryptionMethod = HuaweiEncryptionMethod(rawValue: method) else {
            throw HuaweiTransactionCryptoError.unsupportedEncryptionMethod(method)
        }
        guard [16, 24, 32].contains(key.count) else { throw HuaweiTransactionCryptoError.invalidKeyLength }

        if encryptionMethod == .aesGCM {
            guard iv.count == 12 || iv.count == 16 else { throw HuaweiTransactionCryptoError.invalidIVLength }
            if operation == CCOperation(kCCEncrypt) {
                let sealed = try AES.GCM.seal(input, using: SymmetricKey(data: key), nonce: AES.GCM.Nonce(data: iv))
                return sealed.ciphertext + sealed.tag
            }
            guard input.count >= 16 else { throw HuaweiTransactionCryptoError.cryptographicOperationFailed }
            let ciphertext = Data(input.dropLast(16))
            let tag = Data(input.suffix(16))
            let box = try AES.GCM.SealedBox(nonce: AES.GCM.Nonce(data: iv), ciphertext: ciphertext, tag: tag)
            do {
                return try AES.GCM.open(box, using: SymmetricKey(data: key))
            } catch {
                throw HuaweiTransactionCryptoError.cryptographicOperationFailed
            }
        }

        guard iv.count == 16 else { throw HuaweiTransactionCryptoError.invalidIVLength }

        let outputCapacity = input.count + kCCBlockSizeAES128
        var output = Data(count: outputCapacity)
        var outputLength = 0
        let status = key.withUnsafeBytes { keyBytes in
            iv.withUnsafeBytes { ivBytes in
                input.withUnsafeBytes { inputBytes in
                    output.withUnsafeMutableBytes { outputBytes in
                        CCCrypt(
                            operation,
                            CCAlgorithm(kCCAlgorithmAES),
                            CCOptions(kCCOptionPKCS7Padding),
                            keyBytes.baseAddress,
                            key.count,
                            ivBytes.baseAddress,
                            inputBytes.baseAddress,
                            input.count,
                            outputBytes.baseAddress,
                            outputCapacity,
                            &outputLength
                        )
                    }
                }
            }
        }
        guard status == kCCSuccess else {
            throw HuaweiTransactionCryptoError.cryptographicOperationFailed
        }
        output.removeSubrange(outputLength..<output.count)
        return output
    }

    private static func uniqueValue(_ tag: UInt8, in tlv: HuaweiTLV) throws -> Data? {
        let values = tlv.allValues(for: tag)
        guard values.count <= 1 else {
            throw HuaweiTransactionCryptoError.malformedEnvelope(String(format: "tag 0x%02x is duplicated", tag))
        }
        return values.first
    }

    private static func validateAuthVersion(_ version: UInt8) throws {
        guard [0x01, 0x02, 0x03, 0x04].contains(version) else {
            throw HuaweiAuthenticationError.unsupportedAuthenticationVersion(version)
        }
    }
}

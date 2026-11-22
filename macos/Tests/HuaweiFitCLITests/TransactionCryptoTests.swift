import Foundation
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class TransactionCryptoTests: XCTestCase {
    func testAESCBCAgainstNISTBlockAndPKCS7RoundTrip() throws {
        let key = data("2b7e151628aed2a6abf7158809cf4f3c")
        let iv = data("000102030405060708090a0b0c0d0e0f")
        let plaintext = data("6bc1bee22e409f96e93d7e117393172a")

        let encrypted = try HuaweiTransactionCrypto.encrypt(plaintext, key: key, method: 0x00, iv: iv)

        XCTAssertEqual(Data(encrypted.prefix(16)), data("7649abac8119b246cee98e9b12e9197d"))
        XCTAssertEqual(encrypted.count, 32) // PKCS#7 adds a full padding block.
        XCTAssertEqual(try HuaweiTransactionCrypto.decrypt(encrypted, key: key, method: 0x00, iv: iv), plaintext)
    }

    func testAESGCMAgainstNISTEmptyMessageVectorAndRejectsTampering() throws {
        let key = Data(repeating: 0, count: 16)
        let iv = Data(repeating: 0, count: 12)
        let expectedTag = data("58e2fccefa7e3061367f1d57a4e7455a")

        let encrypted = try HuaweiTransactionCrypto.encrypt(Data(), key: key, method: 0x01, iv: iv)

        XCTAssertEqual(encrypted, expectedTag)
        XCTAssertEqual(try HuaweiTransactionCrypto.decrypt(encrypted, key: key, method: 0x01, iv: iv), Data())
        var tampered = encrypted
        tampered[tampered.startIndex] ^= 0x01
        XCTAssertThrowsError(try HuaweiTransactionCrypto.decrypt(tampered, key: key, method: 0x01, iv: iv))
    }

    func testHuaweiEnvelopeRoundTripsAndRejectsDuplicateSecurityFields() throws {
        let key = Data(repeating: 0x31, count: 16)
        let iv = Data(repeating: 0x42, count: 16)
        let plainTLV = HuaweiTLV.encode([(0x01, Data([0x7f, 0x00])), (0x02, Data("account".utf8))])
        let envelope = try HuaweiTransactionCrypto.encryptEnvelope(plaintext: plainTLV, key: key, method: 0x01, iv: iv)

        XCTAssertEqual(try HuaweiTransactionCrypto.decryptEnvelope(payload: envelope, key: key, method: 0x01), plainTLV)
        var duplicated = envelope
        duplicated.append(HuaweiTLV.encode([(0x7c, Data([0x01]))]))
        XCTAssertThrowsError(try HuaweiTransactionCrypto.decryptEnvelope(payload: duplicated, key: key, method: 0x01))
    }

    func testCounterIVMatchesReferenceLayoutAndWraps() throws {
        let randomBytes = Data((0..<12).map(UInt8.init))
        let iv = try HuaweiTransactionCrypto.nextIV(counter: 0x01020304, supportType: 0x00) { count in
            XCTAssertEqual(count, 12)
            return randomBytes
        }
        XCTAssertEqual(iv.nextCounter, 0x01020305)
        XCTAssertEqual(iv.iv, Data([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 1, 2, 3, 5]))

        let wrapped = try HuaweiTransactionCrypto.nextIV(counter: UInt32.max, supportType: 0x00) { _ in randomBytes }
        XCTAssertEqual(wrapped.nextCounter, 1)
        XCTAssertEqual(Array(wrapped.iv[12..<16]), [0, 0, 0, 1])
    }

    private func data(_ hex: String) -> Data {
        var output = Data()
        var index = hex.startIndex
        while index < hex.endIndex {
            let next = hex.index(index, offsetBy: 2)
            output.append(UInt8(hex[index..<next], radix: 16)!)
            index = next
        }
        return output
    }
}

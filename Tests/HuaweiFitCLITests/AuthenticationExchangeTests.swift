import Foundation
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class AuthenticationExchangeTests: XCTestCase {
    func testDeviceStatusTreatsKnownReferenceValuesAndRejectsAmbiguity() throws {
        XCTAssertEqual(
            try HuaweiAuthenticationExchanges.parseDeviceStatus(Data()),
            .notReported
        )
        XCTAssertEqual(
            try HuaweiAuthenticationExchanges.parseDeviceStatus(HuaweiTLV.encode([(0x01, Data([0x00]))])),
            .reported(0x00)
        )
        XCTAssertEqual(
            try HuaweiAuthenticationExchanges.parseDeviceStatus(HuaweiTLV.encode([(0x01, Data([0x01]))])),
            .reported(0x01)
        )
        XCTAssertThrowsError(try HuaweiAuthenticationExchanges.parseDeviceStatus(
            HuaweiTLV.encode([(0x01, Data([0x02]))])
        ))
        XCTAssertThrowsError(try HuaweiAuthenticationExchanges.parseDeviceStatus(
            HuaweiTLV.encode([(0x01, Data([0x00])), (0x01, Data([0x01]))])
        ))
    }

    func testPINResponseIsDecryptedWithVersionSpecificDigestSecret() throws {
        let pin = Data("synthetic-pin".utf8)
        let iv = Data(repeating: 0x5a, count: 16)
        let secret = try HuaweiTransactionCrypto.digestSecret(for: 0x03)
        let ciphertext = try HuaweiTransactionCrypto.encrypt(pin, key: secret, method: 0x00, iv: iv)
        let payload = HuaweiTLV.encode([(0x01, ciphertext), (0x02, iv)])

        XCTAssertEqual(
            try HuaweiAuthenticationExchanges.parsePinCode(payload, authVersion: 0x03, encryptionMethod: 0x00),
            pin
        )
        let duplicate = payload + HuaweiTLV.encode([(0x02, iv)])
        XCTAssertThrowsError(try HuaweiAuthenticationExchanges.parsePinCode(
            duplicate,
            authVersion: 0x03,
            encryptionMethod: 0x00
        ))
    }

    func testBondParametersAndBondRequestUseReferenceFieldsAndCounter() throws {
        let identity = try HuaweiClientIdentity.make(
            addressSuffix: Data([0xaa, 0xbb, 0xcc]),
            androidIDBytes: Data(repeating: 0x11, count: 16)
        )
        let request = try HuaweiTLV.parse(HuaweiAuthenticationExchanges.bondParametersRequestPayload(identity: identity))
        XCTAssertEqual(request.allValues(for: 0x03).first, identity.bondSerial)
        XCTAssertEqual(request.allValues(for: 0x04).first, Data([0x02]))
        XCTAssertEqual(request.allValues(for: 0x07).first, identity.bondAddress)

        let parameters = try HuaweiAuthenticationExchanges.parseBondParameters(HuaweiTLV.encode([
            (0x01, Data([0x00])),
            (0x09, Data([0x01, 0x02, 0x03, 0x04])),
        ]))
        XCTAssertEqual(parameters, HuaweiBondParameters(status: 0, encryptionCounter: 0x01020304))
        XCTAssertTrue(parameters.requiresBondRequest(isHiChainLite: false))
        XCTAssertFalse(HuaweiBondParameters(status: 1, encryptionCounter: 0).requiresBondRequest(isHiChainLite: false))
        XCTAssertTrue(HuaweiBondParameters(status: 1, encryptionCounter: 0).requiresBondRequest(isHiChainLite: true))

        let credential = Data((0..<16).map(UInt8.init))
        let firstKey = Data(repeating: 0x77, count: 16)
        let iv = Data(repeating: 0x33, count: 16)
        let bondPayload = try HuaweiAuthenticationExchanges.bondRequestPayload(
            identity: identity,
            credential: credential,
            authenticationMode: 0x02,
            authVersion: 0x03,
            firstKey: firstKey,
            encryptionMethod: 0x00,
            deviceBluetoothAddress: "AA:BB:CC:DD:EE:FF",
            iv: iv
        )
        let bond = try HuaweiTLV.parse(bondPayload)
        XCTAssertEqual(bond.allValues(for: 0x03).first, Data([0x00]))
        XCTAssertEqual(bond.allValues(for: 0x05).first, identity.bondSerial)
        XCTAssertEqual(bond.allValues(for: 0x07).first, iv)
        let encryptedCredential = try XCTUnwrap(bond.allValues(for: 0x06).first)
        XCTAssertEqual(
            try HuaweiTransactionCrypto.decrypt(encryptedCredential, key: firstKey, method: 0x00, iv: iv),
            credential
        )
    }

    func testBondEncryptionKeyMatchesIndependentReferenceVector() throws {
        XCTAssertEqual(
            try HuaweiTransactionCrypto.deriveBondEncryptionKey(
                authVersion: 0x01,
                bluetoothAddress: "AA:BB:CC:DD:EE:FF"
            ),
            data("14df9feb9752983c711b5bbb63ed8bab")
        )
        XCTAssertEqual(
            try HuaweiTransactionCrypto.deriveBondEncryptionKey(
                authVersion: 0x03,
                bluetoothAddress: "AABBCCDDEEFF"
            ),
            data("2d4105e1e5c1ba3502c89311ffa1e997")
        )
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

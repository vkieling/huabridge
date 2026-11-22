import Foundation
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class ProtocolTests: XCTestCase {
    func testLinkParametersRequestMatchesGadgetbridgeFrameLayout() {
        XCTAssertEqual(
            [UInt8](HuaweiLinkParameters.request()),
            [0x5a, 0x00, 0x0b, 0x00, 0x01, 0x01, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00, 0xf1, 0x3b]
        )
    }

    func testCRC16MatchesKnownHuaweiRequestVector() {
        let request = [UInt8](HuaweiLinkParameters.request())
        XCTAssertEqual(HuaweiCRC16.calculate(request.dropLast(2)), 0xf13b)
    }

    func testDecoderAcceptsPartialReadsAndValidatesCRC() throws {
        let request = Data(HuaweiLinkParameters.request())
        var decoder = HuaweiFrameDecoder()

        XCTAssertTrue(try decoder.append(request.prefix(3)).isEmpty)
        XCTAssertTrue(try decoder.append(request.dropFirst(3).prefix(4)).isEmpty)
        let messages = try decoder.append(request.dropFirst(7))

        XCTAssertEqual(messages.count, 1)
        XCTAssertEqual(messages[0].serviceID, 0x01)
        XCTAssertEqual(messages[0].commandID, 0x01)
        XCTAssertEqual(messages[0].payload, Data([0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00]))
    }

    func testDecoderAcceptsMultipleFramesInOneRead() throws {
        let request = HuaweiLinkParameters.request()
        var decoder = HuaweiFrameDecoder()
        let messages = try decoder.append(request + request)
        XCTAssertEqual(messages.count, 2)
    }

    func testDecoderRejectsBadCRC() {
        var bytes = [UInt8](HuaweiLinkParameters.request())
        bytes[bytes.count - 1] ^= 0xff
        var decoder = HuaweiFrameDecoder()
        XCTAssertThrowsError(try decoder.append(Data(bytes)))
    }

    func testTLVParsesMultiByteLengthAndKeepsRepeatedTags() throws {
        let value = Data((0..<130).map { UInt8($0) })
        var encoded = Data([0x2a, 0x81, 0x02])
        encoded.append(value)
        encoded.append(contentsOf: [0x2a, 0x00])

        let parsed = try HuaweiTLV.parse(encoded)
        XCTAssertEqual(parsed.values.count, 2)
        XCTAssertEqual(parsed.firstValue(for: 0x2a), value)
        XCTAssertEqual(parsed.values[1].value, Data())
    }

    func testTLVRejectsTruncatedValuesAndLengthVarints() {
        XCTAssertThrowsError(try HuaweiTLV.parse(Data([0x01, 0x02, 0xff])))
        XCTAssertThrowsError(try HuaweiTLV.parse(Data([0x01, 0x80])))
    }

    func testLinkParameterDecoderDoesNotExposeServerNonce() throws {
        let payload = Data([
            0x01, 0x01, 0x02,
            0x02, 0x02, 0x00, 0xf4,
            0x03, 0x02, 0x00, 0x14,
            0x05, 0x12, 0x00, 0x02,
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
            0x07, 0x01, 0x02,
            0x08, 0x01, 0x01,
            0x09, 0x01, 0x00,
            0x0c, 0x01, 0x01,
        ])

        let values = try HuaweiLinkParameters.parse(payload)
        XCTAssertEqual(values["protocolVersion"] as? UInt8, 2)
        XCTAssertEqual(values["sliceSize"] as? UInt16, 244)
        XCTAssertEqual(values["mtu"] as? UInt16, 20)
        XCTAssertEqual(values["authenticationVersion"] as? UInt8, 2)
        XCTAssertEqual(values["serverNonceLength"] as? Int, 16)
        XCTAssertNil(values["serverNonce"])
    }

    func testLinkParameterDecoderRequiresAuthenticationNonceField() {
        XCTAssertThrowsError(try HuaweiLinkParameters.parse(Data([0x01, 0x01, 0x02])))
    }

    func testTypedLinkParametersRejectDuplicateSecurityFieldsAndUnexpectedNonceLength() {
        let nonce = Data(repeating: 0x5a, count: 16)
        let authentication: (tag: UInt8, value: Data) = (0x05, Data([0x00, 0x01]) + nonce)
        let duplicateSupportType = HuaweiTLV.encode([
            authentication,
            (0x07, Data([0x00])),
            (0x07, Data([0x02])),
        ])
        XCTAssertThrowsError(try HuaweiLinkParameters.parseTyped(duplicateSupportType))

        let oversizedNonce = HuaweiTLV.encode([
            (0x05, Data([0x00, 0x01]) + Data(repeating: 0x5a, count: 17)),
        ])
        XCTAssertThrowsError(try HuaweiLinkParameters.parseTyped(oversizedNonce))
    }

    func testDecoderReassemblesFragmentsInSequence() throws {
        let content = Data([0x01, 0x01, 0xaa, 0xbb, 0xcc])
        let first = makeFragment(marker: 0x01, flag: 0, content: Data(content.prefix(3)))
        let last = makeFragment(marker: 0x03, flag: 1, content: Data(content.dropFirst(3)))
        var decoder = HuaweiFrameDecoder()

        XCTAssertTrue(try decoder.append(first).isEmpty)
        let messages = try decoder.append(last)
        XCTAssertEqual(messages.count, 1)
        XCTAssertEqual(messages[0].serviceID, 0x01)
        XCTAssertEqual(messages[0].commandID, 0x01)
        XCTAssertEqual(messages[0].payload, Data([0xaa, 0xbb, 0xcc]))
    }

    func testDecoderRejectsOutOfOrderFragments() {
        let first = makeFragment(marker: 0x01, flag: 0, content: Data([0x01, 0x01]))
        let outOfOrderFinal = makeFragment(marker: 0x03, flag: 2, content: Data([0xaa]))
        var decoder = HuaweiFrameDecoder()

        XCTAssertNoThrow(try decoder.append(first))
        XCTAssertThrowsError(try decoder.append(outOfOrderFinal))
    }

    private func makeFragment(marker: UInt8, flag: UInt8, content: Data) -> Data {
        let declaredLength = content.count + 2
        var frame = Data([0x5a, UInt8((declaredLength >> 8) & 0xff), UInt8(declaredLength & 0xff), marker, flag])
        frame.append(content)
        let crc = HuaweiCRC16.calculate(frame)
        frame.append(UInt8((crc >> 8) & 0xff))
        frame.append(UInt8(crc & 0xff))
        return frame
    }
}

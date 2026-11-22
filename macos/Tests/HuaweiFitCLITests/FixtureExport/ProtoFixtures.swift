import Foundation
@testable import HuaweiWatchCore

// Proto fixtures: CRC-16, Huawei TLV and Huawei frame encode/decode.
// Sources: HuaweiProtocolTests.swift; HuaweiProtocol.swift (CRC/TLV/frame ports of
// devices/huawei/HuaweiPacket.java, HuaweiTLV.java and CheckSums.java).

enum ProtoFixtures {
    static func documents() throws -> [FixtureSuite] {
        [crc16(), tlv(), frame()]
    }

    private static func crc16() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/ProtoFixtures.swift"
        let linkRequest = Data(HuaweiLinkParameters.request())
        let cases: [FixtureCase] = [
            FixtureCase(
                name: "empty",
                source: "HuaweiCRC16.calculate (ProtocolTests.testCRC16MatchesKnownHuaweiRequestVector)",
                input: ["bytesHex": ""],
                expected: crcExpected(Data())
            ),
            FixtureCase(
                name: "single-zero",
                source: "HuaweiCRC16.calculate",
                input: ["bytesHex": "00"],
                expected: crcExpected(Data([0x00]))
            ),
            FixtureCase(
                name: "single-ff",
                source: "HuaweiCRC16.calculate",
                input: ["bytesHex": "ff"],
                expected: crcExpected(Data([0xff]))
            ),
            FixtureCase(
                name: "ascii-123456789",
                source: "HuaweiCRC16.calculate",
                input: ["bytesHex": FixtureJSON.hex(Data("123456789".utf8))],
                expected: crcExpected(Data("123456789".utf8))
            ),
            FixtureCase(
                name: "link-parameters-request-without-crc",
                source: "ProtocolTests.testCRC16MatchesKnownHuaweiRequestVector",
                input: ["bytesHex": FixtureJSON.hex(linkRequest.dropLast(2))],
                expected: crcExpected(Data(linkRequest.dropLast(2)))
            ),
            FixtureCase(
                name: "header-only",
                source: "HuaweiCRC16.calculate",
                input: ["bytesHex": "5a000b0001"],
                expected: crcExpected(Data([0x5a, 0x00, 0x0b, 0x00, 0x01]))
            ),
            FixtureCase(
                name: "every-byte-value",
                source: "HuaweiCRC16.calculate",
                input: ["bytesHex": FixtureJSON.hex(Data((0..<256).map(UInt8.init)))],
                expected: crcExpected(Data((0..<256).map(UInt8.init)))
            ),
        ]
        return FixtureSuite(group: "proto", name: "crc16", generatedBy: generatedBy, cases: cases)
    }

    private static func crcExpected(_ data: Data) -> [String: Any] {
        let crc = HuaweiCRC16.calculate(data)
        return ["crc16": Int(crc), "crc16Hex": String(format: "%04x", crc)]
    }

    private static func tlv() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/ProtoFixtures.swift"
        var cases: [FixtureCase] = []

        let encodings: [(String, [(tag: UInt8, value: Data)], String)] = [
            ("encode-empty-tags-01-02-03-04", [0x01, 0x02, 0x03, 0x04].map { (tag: $0, value: Data()) },
             "ProtocolTests.testLinkParametersRequestMatchesGadgetbridgeFrameLayout / HuaweiTLV.encodeEmptyTags"),
            ("encode-empty-value", [(0x2a, Data())], "AuthenticationAndAccountTests.testTLVEncodingRoundTripsStringBinaryAndEmptyFields"),
            ("encode-string-binary-and-empty", [
                (0x01, Data("12345678901234567".utf8)),
                (0x02, Data([0xaa, 0xbb])),
                (0x03, Data()),
            ], "AuthenticationAndAccountTests.testTLVEncodingRoundTripsStringBinaryAndEmptyFields"),
            ("encode-repeated-tags", [
                (0x2a, Data("first".utf8)),
                (0x2a, Data("second".utf8)),
            ], "HuaweiTLV.encode (repeated tags are preserved)"),
            ("encode-length-127", [(0x01, patternedBytes(count: 127))], "HuaweiTLV.encodeLength boundary 127"),
            ("encode-length-128", [(0x01, patternedBytes(count: 128))], "HuaweiTLV.encodeLength boundary 128"),
            ("encode-length-16383", [(0x01, patternedBytes(count: 16_383))], "HuaweiTLV.encodeLength boundary 16383"),
            ("encode-length-16384", [(0x01, patternedBytes(count: 16_384))], "HuaweiTLV.encodeLength boundary 16384"),
        ]
        for (name, fields, source) in encodings {
            cases.append(FixtureCase(
                name: name,
                source: source,
                input: ["fields": fields.map { ["tag": Int($0.tag), "valueHex": FixtureJSON.hex($0.value)] }],
                expected: ["encodedHex": FixtureJSON.hex(HuaweiTLV.encode(fields))]
            ))
        }

        let parses: [(String, Data, String)] = [
            ("parse-empty", Data(), "HuaweiTLV.parse empty input"),
            ("parse-single-empty", Data([0x2a, 0x00]), "HuaweiTLV.parse"),
            ("parse-length-127", HuaweiTLV.encode([(0x01, patternedBytes(count: 127))]), "HuaweiTLV.decodeVarInt boundary 127"),
            ("parse-length-128", HuaweiTLV.encode([(0x01, patternedBytes(count: 128))]), "HuaweiTLV.decodeVarInt boundary 128"),
            ("parse-length-16383", HuaweiTLV.encode([(0x01, patternedBytes(count: 16_383))]), "HuaweiTLV.decodeVarInt boundary 16383"),
            ("parse-length-16384", HuaweiTLV.encode([(0x01, patternedBytes(count: 16_384))]), "HuaweiTLV.decodeVarInt boundary 16384"),
        ]
        for (name, payload, source) in parses {
            let tlv = try! HuaweiTLV.parse(payload)
            cases.append(FixtureCase(
                name: name,
                source: source,
                input: ["bytesHex": FixtureJSON.hex(payload)],
                expected: ["fields": FixtureJSON.fields(tlv), "count": tlv.values.count]
            ))
        }

        let value130 = Data((0..<130).map { UInt8($0) })
        var multiByte = Data([0x2a, 0x81, 0x02])
        multiByte.append(value130)
        multiByte.append(contentsOf: [0x2a, 0x00])
        let multiParsed = try! HuaweiTLV.parse(multiByte)
        cases.append(FixtureCase(
            name: "parse-multi-byte-length-and-repeated-tags",
            source: "ProtocolTests.testTLVParsesMultiByteLengthAndKeepsRepeatedTags",
            input: ["bytesHex": FixtureJSON.hex(multiByte)],
            expected: ["fields": FixtureJSON.fields(multiParsed), "count": multiParsed.values.count]
        ))

        let malformed: [(String, Data, Int?, String)] = [
            ("parse-truncated-value", Data([0x01, 0x02, 0xff]), nil,
             "ProtocolTests.testTLVRejectsTruncatedValuesAndLengthVarints"),
            ("parse-truncated-length-varint", Data([0x01, 0x80]), nil,
             "ProtocolTests.testTLVRejectsTruncatedValuesAndLengthVarints"),
            ("parse-five-byte-varint-truncated", Data([0x01, 0x81, 0x81, 0x81, 0x81]), nil,
             "HuaweiTLV.decodeVarInt five-byte limit"),
            ("parse-six-byte-varint", Data([0x01, 0x81, 0x81, 0x81, 0x81, 0x81, 0x00]), nil,
             "HuaweiTLV.decodeVarInt five-byte limit"),
            ("parse-length-exceeds-limit", HuaweiTLV.encode([(0x01, patternedBytes(count: 11))]), 10,
             "HuaweiTLV.parse maximumValueLength"),
        ]
        for (name, payload, limit, source) in malformed {
            let attempt: (HuaweiTLV?, Error?) = {
                do {
                    if let limit {
                        return (try HuaweiTLV.parse(payload, maximumValueLength: limit), nil)
                    }
                    return (try HuaweiTLV.parse(payload), nil)
                } catch {
                    return (nil, error)
                }
            }()
            var input: [String: Any] = ["bytesHex": FixtureJSON.hex(payload)]
            if let limit { input["maximumValueLength"] = limit }
            cases.append(FixtureCase(
                name: name,
                source: source,
                input: input,
                expected: attempt.1.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["fields": []]
            ))
        }

        return FixtureSuite(group: "proto", name: "tlv", generatedBy: generatedBy, cases: cases)
    }

    private static func frame() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/ProtoFixtures.swift"
        var cases: [FixtureCase] = []

        let linkRequest = Data(HuaweiLinkParameters.request())
        cases.append(FixtureCase(
            name: "encode-link-parameters-request",
            source: "ProtocolTests.testLinkParametersRequestMatchesGadgetbridgeFrameLayout",
            input: ["service": 0x01, "command": 0x01, "payloadHex": "0100020003000400", "sliceSize": 244],
            expected: ["framesHex": [FixtureJSON.hex(linkRequest)]]
        ))

        let plain = try! HuaweiFrameEncoder.encode(serviceID: 0x1a, commandID: 0x05, payload: Data([0x01, 0x00]))
        cases.append(FixtureCase(
            name: "encode-unfragmented",
            source: "AuthenticationAndAccountTests.testGenericFrameEncoderRoundTripsUnfragmentedMessage",
            input: ["service": 0x1a, "command": 0x05, "payloadHex": "0100", "sliceSize": 244],
            expected: ["framesHex": plain.map(FixtureJSON.hex)]
        ))

        let fragmented = try! HuaweiFrameEncoder.encode(
            serviceID: 0x01, commandID: 0x13, payload: Data(0..<8), sliceSize: 4
        )
        cases.append(FixtureCase(
            name: "encode-fragmented-slice-4",
            source: "AuthenticationAndAccountTests.testGenericFrameEncoderFragmentsAndDecoderReassemblesMessage",
            input: ["service": 0x01, "command": 0x13, "payloadHex": FixtureJSON.hex(Data(0..<8)), "sliceSize": 4],
            expected: ["framesHex": fragmented.map(FixtureJSON.hex)]
        ))

        let exactFit = try! HuaweiFrameEncoder.encode(
            serviceID: 0x2c, commandID: 0x05, payload: Data([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]), sliceSize: 8
        )
        cases.append(FixtureCase(
            name: "encode-exact-slice-fit",
            source: "HuaweiFrameEncoder.encode content.count == sliceSize",
            input: ["service": 0x2c, "command": 0x05, "payloadHex": "aabbccddeeff", "sliceSize": 8],
            expected: ["framesHex": exactFit.map(FixtureJSON.hex)]
        ))

        let tooMany = fixtureAttempt {
            try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: 0x01, payload: Data(repeating: 0x55, count: 300), sliceSize: 1)
        }
        cases.append(FixtureCase(
            name: "encode-more-than-256-fragments",
            source: "HuaweiFrameEncoder.encode fragment-count limit",
            input: ["service": 0x01, "command": 0x01, "payloadHex": FixtureJSON.hex(Data(repeating: 0x55, count: 300)), "sliceSize": 1],
            expected: tooMany.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["framesHex": tooMany.value!.map(FixtureJSON.hex)]
        ))

        let zeroSlice = fixtureAttempt {
            try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: 0x01, payload: Data(), sliceSize: 0)
        }
        cases.append(FixtureCase(
            name: "encode-zero-slice-size",
            source: "HuaweiFrameEncoder.encode slice-size guard",
            input: ["service": 0x01, "command": 0x01, "payloadHex": "", "sliceSize": 0],
            expected: zeroSlice.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["framesHex": []]
        ))

        // Decoder cases are described by the exact chunks a transport delivered.
        cases.append(decodeCase(
            name: "decode-unfragmented",
            source: "AuthenticationAndAccountTests.testGenericFrameEncoderRoundTripsUnfragmentedMessage",
            chunks: [plain[0]],
            expectedMessages: [["service": 0x1a, "command": 0x05, "payloadHex": "0100"]]
        ))
        cases.append(decodeCase(
            name: "decode-partial-reads",
            source: "ProtocolTests.testDecoderAcceptsPartialReadsAndValidatesCRC",
            chunks: [
                Data(linkRequest.prefix(3)),
                Data(linkRequest.dropFirst(3).prefix(4)),
                Data(linkRequest.dropFirst(7)),
            ],
            expectedMessages: [["service": 0x01, "command": 0x01, "payloadHex": "0100020003000400"]]
        ))
        cases.append(decodeCase(
            name: "decode-two-frames-in-one-read",
            source: "ProtocolTests.testDecoderAcceptsMultipleFramesInOneRead",
            chunks: [linkRequest + linkRequest],
            expectedMessages: [
                ["service": 0x01, "command": 0x01, "payloadHex": "0100020003000400"],
                ["service": 0x01, "command": 0x01, "payloadHex": "0100020003000400"],
            ]
        ))

        let content = Data([0x01, 0x01, 0xaa, 0xbb, 0xcc])
        let first = makeFragment(marker: 0x01, flag: 0, content: Data(content.prefix(3)))
        let last = makeFragment(marker: 0x03, flag: 1, content: Data(content.dropFirst(3)))
        cases.append(decodeCase(
            name: "decode-reassembled-fragments",
            source: "ProtocolTests.testDecoderReassemblesFragmentsInSequence",
            chunks: [first, last],
            expectedMessages: [["service": 0x01, "command": 0x01, "payloadHex": "aabbcc"]]
        ))

        var badCRC = [UInt8](linkRequest)
        badCRC[badCRC.count - 1] ^= 0xff
        cases.append(decodeCase(
            name: "decode-bad-crc",
            source: "ProtocolTests.testDecoderRejectsBadCRC",
            chunks: [Data(badCRC)],
            error: "checksum"
        ))
        cases.append(decodeCase(
            name: "decode-unexpected-magic",
            source: "HuaweiFrameDecoder.append magic-byte guard",
            chunks: [Data([0x5b, 0x00, 0x0b, 0x00, 0x01, 0x01, 0x00, 0x00])],
            error: "malformed"
        ))
        cases.append(decodeCase(
            name: "decode-declared-length-too-small",
            source: "HuaweiFrameDecoder.append declared-length guard",
            chunks: [Data([0x5a, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00])],
            error: "malformed"
        ))
        cases.append(decodeCase(
            name: "decode-out-of-order-final-fragment",
            source: "ProtocolTests.testDecoderRejectsOutOfOrderFragments",
            chunks: [
                makeFragment(marker: 0x01, flag: 0, content: Data([0x01, 0x01])),
                makeFragment(marker: 0x03, flag: 2, content: Data([0xaa])),
            ],
            error: "malformed"
        ))
        cases.append(decodeCase(
            name: "decode-unknown-fragment-marker",
            source: "HuaweiFrameDecoder.decodeFrame marker guard",
            chunks: [makeFragment(marker: 0x04, flag: 0, content: Data([0x01, 0x01]))],
            error: "unsupported"
        ))
        cases.append(decodeCase(
            name: "decode-unfragmented-during-reassembly",
            source: "HuaweiFrameDecoder.decodeFrame reassembly guard",
            chunks: [
                makeFragment(marker: 0x01, flag: 0, content: Data([0x01, 0x01])),
                makeFragment(marker: 0x00, flag: 0, content: Data([0x01, 0x01, 0xaa])),
            ],
            error: "malformed"
        ))

        return FixtureSuite(group: "proto", name: "frame", generatedBy: generatedBy, cases: cases)
    }

    private static func decodeCase(
        name: String,
        source: String,
        chunks: [Data],
        expectedMessages: [[String: Any]] = [],
        error: String? = nil
    ) -> FixtureCase {
        var expected: [String: Any] = ["messages": expectedMessages]
        if let error {
            expected = ["error": ["kind": error]]
        }
        return FixtureCase(
            name: name,
            source: source,
            input: ["chunksHex": chunks.map(FixtureJSON.hex)],
            expected: expected
        )
    }

    private static func makeFragment(marker: UInt8, flag: UInt8, content: Data) -> Data {
        let declaredLength = content.count + 2
        var frame = Data([0x5a, UInt8((declaredLength >> 8) & 0xff), UInt8(declaredLength & 0xff), marker, flag])
        frame.append(content)
        let crc = HuaweiCRC16.calculate(frame)
        frame.append(UInt8((crc >> 8) & 0xff))
        frame.append(UInt8(crc & 0xff))
        return frame
    }

    private static func patternedBytes(count: Int) -> Data {
        Data((0..<count).map { UInt8(truncatingIfNeeded: ($0 * 37) & 0xff) })
    }
}

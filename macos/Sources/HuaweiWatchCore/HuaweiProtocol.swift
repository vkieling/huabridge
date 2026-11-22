import Foundation

public enum HuaweiProtocolError: Error, LocalizedError, Equatable {
    case malformed(String)
    case unsupported(String)
    case checksum(expected: UInt16, actual: UInt16)

    public var errorDescription: String? {
        switch self {
        case .malformed(let message): return "Malformed Huawei packet: \(message)"
        case .unsupported(let message): return "Unsupported Huawei packet: \(message)"
        case .checksum(let expected, let actual):
            return String(format: "Huawei packet CRC mismatch (received 0x%04x, calculated 0x%04x)", expected, actual)
        }
    }
}

public enum HuaweiCRC16 {
    /// Matches Gadgetbridge CheckSums.getCRC16(data, 0x0000).
    public static func calculate(_ bytes: some Sequence<UInt8>, initialValue: UInt16 = 0) -> UInt16 {
        var crc = UInt32(initialValue)
        for byte in bytes {
            crc = ((crc >> 8) | (crc << 8)) & 0xffff
            crc ^= UInt32(byte)
            crc ^= (crc & 0xff) >> 4
            crc ^= (crc << 12) & 0xffff
            crc ^= ((crc & 0xff) << 5) & 0xffff
        }
        return UInt16(crc & 0xffff)
    }
}

public struct HuaweiTLV {
    public private(set) var values: [(tag: UInt8, value: Data)] = []

    public func firstValue(for tag: UInt8) -> Data? {
        values.first(where: { $0.tag == tag })?.value
    }

    public func allValues(for tag: UInt8) -> [Data] {
        values.filter { $0.tag == tag }.map(\.value)
    }

    public static func parse(_ data: Data, maximumValueLength: Int = 1_048_576) throws -> HuaweiTLV {
        var result = HuaweiTLV()
        let bytes = [UInt8](data)
        var offset = 0

        while offset < bytes.count {
            let tag = bytes[offset]
            offset += 1
            let length = try decodeVarInt(bytes, offset: &offset)
            guard length <= maximumValueLength else {
                throw HuaweiProtocolError.malformed("TLV value length \(length) exceeds the configured limit")
            }
            guard length <= bytes.count - offset else {
                throw HuaweiProtocolError.malformed("TLV value extends beyond the packet")
            }
            result.values.append((tag, Data(bytes[offset..<(offset + length)])))
            offset += length
        }
        return result
    }

    public static func encodeEmptyTags(_ tags: [UInt8]) -> Data {
        encode(tags.map { (tag: $0, value: Data()) })
    }

    public static func encode(_ fields: [(tag: UInt8, value: Data)]) -> Data {
        var data = Data()
        for field in fields {
            data.append(field.tag)
            data.append(encodeLength(field.value.count))
            data.append(field.value)
        }
        return data
    }

    public static func encodeString(_ value: String) -> Data {
        Data(value.utf8)
    }

    private static func encodeLength(_ length: Int) -> Data {
        precondition(length >= 0)
        var remainder = length
        var bytes = [UInt8(remainder & 0x7f)]
        remainder >>= 7
        while remainder > 0 {
            bytes.append(UInt8(remainder & 0x7f))
            remainder >>= 7
        }
        bytes.reverse()
        if bytes.count > 1 {
            for index in 0..<(bytes.count - 1) {
                bytes[index] |= 0x80
            }
        }
        return Data(bytes)
    }

    private static func decodeVarInt(_ bytes: [UInt8], offset: inout Int) throws -> Int {
        var value: UInt64 = 0
        var count = 0

        while true {
            guard offset < bytes.count else {
                throw HuaweiProtocolError.malformed("truncated TLV length")
            }
            let byte = bytes[offset]
            offset += 1
            count += 1
            guard count <= 5 else {
                throw HuaweiProtocolError.malformed("TLV length varint is longer than five bytes")
            }
            value = (value << 7) | UInt64(byte & 0x7f)
            guard value <= UInt64(Int.max) else {
                throw HuaweiProtocolError.malformed("TLV length overflows this platform")
            }
            if byte & 0x80 == 0 {
                return Int(value)
            }
        }
    }
}

public enum HuaweiFrameEncoder {
    /// Encodes one Huawei message, splitting its service/command/payload body into
    /// protocol fragments when it exceeds the negotiated per-frame content size.
    public static func encode(serviceID: UInt8, commandID: UInt8, payload: Data, sliceSize: Int = 244) throws -> [Data] {
        guard sliceSize > 0 else {
            throw HuaweiProtocolError.malformed("slice size must be positive")
        }

        var content = Data([serviceID, commandID])
        content.append(payload)
        if content.count <= sliceSize {
            return [try frame(marker: 0, flag: nil, content: content)]
        }

        let chunkSize = min(sliceSize, Int(UInt16.max) - 2)
        let chunkCount = (content.count + chunkSize - 1) / chunkSize
        guard chunkCount >= 2, chunkCount <= 256 else {
            throw HuaweiProtocolError.unsupported("message requires more than 256 fragments")
        }

        var frames: [Data] = []
        frames.reserveCapacity(chunkCount)
        for index in 0..<chunkCount {
            let lower = index * chunkSize
            let upper = min(content.count, lower + chunkSize)
            let marker: UInt8
            if index == 0 {
                marker = 0x01
            } else if index == chunkCount - 1 {
                marker = 0x03
            } else {
                marker = 0x02
            }
            frames.append(try frame(marker: marker, flag: UInt8(truncatingIfNeeded: index), content: Data(content[lower..<upper])))
        }
        return frames
    }

    private static func frame(marker: UInt8, flag: UInt8?, content: Data) throws -> Data {
        let declaredLength = 1 + (flag == nil ? 0 : 1) + content.count
        guard declaredLength <= Int(UInt16.max) else {
            throw HuaweiProtocolError.unsupported("Huawei frame exceeds its 16-bit length field")
        }

        var frame = Data([0x5a, UInt8((declaredLength >> 8) & 0xff), UInt8(declaredLength & 0xff), marker])
        if let flag { frame.append(flag) }
        frame.append(content)
        let crc = HuaweiCRC16.calculate(frame)
        frame.append(UInt8((crc >> 8) & 0xff))
        frame.append(UInt8(crc & 0xff))
        return frame
    }
}

public struct HuaweiMessage: Equatable {
    public let serviceID: UInt8
    public let commandID: UInt8
    public let payload: Data
    /// Full wire bytes, including CRC; captured only when the user explicitly opts in.
    public let wireData: Data
}

public struct HuaweiFrameDecoder {
    private static let maximumFrameLength = 1_048_576
    private static let maximumMessageLength = 1_048_576

    private var input = Data()
    private var fragmentPayload: Data?
    private var fragmentWireData = Data()
    private var nextFragmentFlag: UInt8 = 0

    public mutating func append(_ incoming: Data) throws -> [HuaweiMessage] {
        guard input.count + incoming.count <= Self.maximumFrameLength * 2 else {
            throw HuaweiProtocolError.malformed("receive buffer exceeded the configured limit")
        }
        input.append(incoming)

        var messages: [HuaweiMessage] = []
        while input.count >= 3 {
            guard input[0] == 0x5a else {
                throw HuaweiProtocolError.malformed(String(format: "unexpected magic byte 0x%02x", input[0]))
            }
            let declaredLength = (Int(input[1]) << 8) | Int(input[2])
            guard declaredLength >= 2 else {
                throw HuaweiProtocolError.malformed("declared frame length is too small")
            }
            guard declaredLength <= Self.maximumFrameLength else {
                throw HuaweiProtocolError.malformed("declared frame length exceeds the configured limit")
            }
            let frameLength = declaredLength + 5
            guard input.count >= frameLength else { break }

            let frame = Data(input.prefix(frameLength))
            // Data slices can retain a non-zero startIndex after removeFirst(). Normalize the
            // stream buffer between frames because subsequent parsing indexes from zero.
            input = Data(input.dropFirst(frameLength))
            messages.append(contentsOf: try decodeFrame(frame))
        }
        return messages
    }

    private mutating func decodeFrame(_ frame: Data) throws -> [HuaweiMessage] {
        let bytes = [UInt8](frame)
        guard bytes.count >= 7 else {
            throw HuaweiProtocolError.malformed("frame is shorter than the minimum Huawei message")
        }

        let expectedCRC = (UInt16(bytes[bytes.count - 2]) << 8) | UInt16(bytes[bytes.count - 1])
        let actualCRC = HuaweiCRC16.calculate(bytes.dropLast(2))
        guard expectedCRC == actualCRC else {
            throw HuaweiProtocolError.checksum(expected: expectedCRC, actual: actualCRC)
        }

        let marker = bytes[3]
        if marker == 0 {
            guard bytes.count >= 8 else {
                throw HuaweiProtocolError.malformed("unfragmented frame is missing service or command IDs")
            }
            guard fragmentPayload == nil else {
                throw HuaweiProtocolError.malformed("received an unfragmented message during fragment reassembly")
            }
            let content = Data(bytes[4..<(bytes.count - 2)])
            return [try makeMessage(content: content, wireData: frame)]
        }

        guard marker == 0x01 || marker == 0x02 || marker == 0x03 else {
            throw HuaweiProtocolError.unsupported(String(format: "fragment marker 0x%02x", marker))
        }
        guard bytes.count >= 7 else {
            throw HuaweiProtocolError.malformed("fragment is missing its sequence flag")
        }
        let flag = bytes[4]
        let content = Data(bytes[5..<(bytes.count - 2)])

        switch marker {
        case 0x01:
            guard fragmentPayload == nil, flag == 0 else {
                throw HuaweiProtocolError.malformed("unexpected start-fragment sequence")
            }
            fragmentPayload = content
            fragmentWireData = frame
            nextFragmentFlag = 1
            try checkFragmentLimit()
            return []
        case 0x02, 0x03:
            guard fragmentPayload != nil, flag == nextFragmentFlag else {
                throw HuaweiProtocolError.malformed("fragment sequence is missing, duplicated, or out of order")
            }
            fragmentPayload?.append(content)
            fragmentWireData.append(frame)
            nextFragmentFlag &+= 1
            try checkFragmentLimit()
            if marker == 0x02 { return [] }

            let completeContent = fragmentPayload ?? Data()
            let completeWireData = fragmentWireData
            fragmentPayload = nil
            fragmentWireData = Data()
            nextFragmentFlag = 0
            return [try makeMessage(content: completeContent, wireData: completeWireData)]
        default:
            return []
        }
    }

    private mutating func checkFragmentLimit() throws {
        guard (fragmentPayload?.count ?? 0) <= Self.maximumMessageLength,
              fragmentWireData.count <= Self.maximumMessageLength * 2 else {
            fragmentPayload = nil
            fragmentWireData = Data()
            throw HuaweiProtocolError.malformed("fragmented message exceeded the configured limit")
        }
    }

    private func makeMessage(content: Data, wireData: Data) throws -> HuaweiMessage {
        guard content.count >= 2 else {
            throw HuaweiProtocolError.malformed("message is missing its service or command ID")
        }
        return HuaweiMessage(
            serviceID: content[0],
            commandID: content[1],
            payload: Data(content.dropFirst(2)),
            wireData: wireData
        )
    }
}

public enum HuaweiLinkParameters {
    public static func request() -> Data {
        let payload = HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
        var frame = Data([0x5a, 0x00, UInt8(3 + payload.count), 0x00, 0x01, 0x01])
        frame.append(payload)
        let crc = HuaweiCRC16.calculate(frame)
        frame.append(UInt8((crc >> 8) & 0xff))
        frame.append(UInt8(crc & 0xff))
        return frame
    }

    public static func parse(_ payload: Data) throws -> [String: Any] {
        let tlv = try HuaweiTLV.parse(payload)
        var result: [String: Any] = [:]

        if let value = try uniqueValue(0x01, in: tlv), let parsed = try byte(value, name: "protocol version") {
            result["protocolVersion"] = parsed
        }
        if let value = try uniqueValue(0x02, in: tlv), let parsed = try bigEndianUInt16(value, name: "slice size") {
            result["sliceSize"] = parsed
        }
        if let value = try uniqueValue(0x03, in: tlv), let parsed = try bigEndianUInt16(value, name: "MTU") {
            result["mtu"] = parsed
        }
        if let value = try uniqueValue(0x04, in: tlv), let parsed = try bigEndianUInt16(value, name: "interval") {
            result["interval"] = parsed
        }
        guard let authData = try uniqueValue(0x05, in: tlv), authData.count >= 18 else {
            throw HuaweiProtocolError.malformed("link-parameters response is missing the authentication version/server nonce field")
        }
        result["authenticationVersion"] = authData[1]
        result["serverNonceLength"] = authData.count - 2
        if let value = try uniqueValue(0x07, in: tlv), let parsed = try byte(value, name: "device support type") {
            result["deviceSupportType"] = parsed
        }
        if let value = try uniqueValue(0x08, in: tlv), let parsed = try byte(value, name: "authentication algorithm") {
            result["authenticationAlgorithm"] = parsed
        }
        if let value = try uniqueValue(0x09, in: tlv), let parsed = try byte(value, name: "bond state") {
            result["bondState"] = parsed
        }
        if let value = try uniqueValue(0x0c, in: tlv), let parsed = try byte(value, name: "encryption method") {
            result["encryptionMethod"] = parsed
        }
        return result
    }

    public static func parseTyped(_ payload: Data) throws -> HuaweiLinkParametersValue {
        let tlv = try HuaweiTLV.parse(payload)
        guard let authData = try uniqueValue(0x05, in: tlv), authData.count == 18 else {
            throw HuaweiProtocolError.malformed("link-parameters authentication field must contain a version and exactly 16 nonce bytes")
        }

        return HuaweiLinkParametersValue(
            protocolVersion: try optionalByte(uniqueValue(0x01, in: tlv), name: "protocol version"),
            sliceSize: try optionalUInt16(uniqueValue(0x02, in: tlv), name: "slice size"),
            mtu: try optionalUInt16(uniqueValue(0x03, in: tlv), name: "MTU"),
            interval: try optionalUInt16(uniqueValue(0x04, in: tlv), name: "interval"),
            authVersion: authData[1],
            serverNonce: Data(authData[2..<18]),
            deviceSupportType: try optionalByte(uniqueValue(0x07, in: tlv), name: "device support type"),
            // Gadgetbridge (DeviceConfig.LinkParams.Response) defaults absent 0x08/0x0C to 0x00.
            // The Watch Fit 4 omits both, so mirror the reference instead of failing closed.
            authenticationAlgorithm: try optionalByte(uniqueValue(0x08, in: tlv), name: "authentication algorithm") ?? 0x00,
            bondState: try optionalByte(uniqueValue(0x09, in: tlv), name: "bond state"),
            encryptionMethod: try optionalByte(uniqueValue(0x0c, in: tlv), name: "encryption method") ?? 0x00
        )
    }

    private static func uniqueValue(_ tag: UInt8, in tlv: HuaweiTLV) throws -> Data? {
        let values = tlv.allValues(for: tag)
        guard values.count <= 1 else {
            throw HuaweiProtocolError.malformed(String(format: "link-parameters tag 0x%02x is duplicated", tag))
        }
        return values.first
    }

    private static func optionalByte(_ data: Data?, name: String) throws -> UInt8? {
        guard let data else { return nil }
        return try byte(data, name: name)
    }

    private static func optionalUInt16(_ data: Data?, name: String) throws -> UInt16? {
        guard let data else { return nil }
        return try bigEndianUInt16(data, name: name)
    }

    private static func byte(_ data: Data, name: String) throws -> UInt8? {
        guard data.count == 1 else {
            throw HuaweiProtocolError.malformed("\(name) TLV must contain exactly one byte")
        }
        return data[0]
    }

    private static func bigEndianUInt16(_ data: Data, name: String) throws -> UInt16? {
        guard data.count == 2 else {
            throw HuaweiProtocolError.malformed("\(name) TLV must contain exactly two bytes")
        }
        return (UInt16(data[0]) << 8) | UInt16(data[1])
    }
}

public struct HuaweiLinkParametersValue: Equatable {
    public let protocolVersion: UInt8?
    public let sliceSize: UInt16?
    public let mtu: UInt16?
    public let interval: UInt16?
    public let authVersion: UInt8
    public let serverNonce: Data
    public let deviceSupportType: UInt8?
    public let authenticationAlgorithm: UInt8?
    public let bondState: UInt8?
    public let encryptionMethod: UInt8?
}

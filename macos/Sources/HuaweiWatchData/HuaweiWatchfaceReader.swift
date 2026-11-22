import Foundation
import HuaweiWatchCore

/// Watchface service `0x27`: device parameters (`27/01`), installed faces (`27/02`) and their
/// display names (`27/06`). Read-only.
public enum HuaweiWatchfaceReader {
    public static let typeFlags: [(bit: UInt8, name: String)] = [
        (1, "current"), (1 << 1, "factory"), (1 << 3, "editable"),
        (1 << 4, "video"), (1 << 5, "photo"), (1 << 6, "trial"), (1 << 7, "kaleidoscope"),
    ]

    public static func read(using channel: HuaweiDataChannel) throws -> [String: Any] {
        var result: [String: Any] = [:]
        do {
            result["parameters"] = try parameters(using: channel)
        } catch {
            result["parametersError"] = error.localizedDescription
        }
        let faces = try installed(using: channel)
        result["faces"] = faces
        if !faces.isEmpty {
            result["names"] = (try? names(using: channel, faces: faces)) ?? [:]
        }
        return result
    }

    static func parameters(using channel: HuaweiDataChannel) throws -> [String: Any] {
        let response = try channel.request(
            serviceID: 0x27,
            commandID: 0x01,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04, 0x05, 0x0e, 0x0f])
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "27/01")
        var result: [String: Any] = [:]
        if let value = tlv.firstValue(for: 0x01) { result["maxVersion"] = HuaweiDataEncoding.string(value) }
        if let value = tlv.firstValue(for: 0x02) { result["width"] = HuaweiDataEncoding.int(value) }
        if let value = tlv.firstValue(for: 0x03) { result["height"] = HuaweiDataEncoding.int(value) }
        if let value = tlv.firstValue(for: 0x04) { result["fileType"] = HuaweiDataEncoding.int(value) }
        if let value = tlv.firstValue(for: 0x05) { result["sort"] = HuaweiDataEncoding.int(value) }
        if let value = tlv.firstValue(for: 0x06) { result["otherVersions"] = HuaweiDataEncoding.string(value) }
        return result
    }

    static func installed(using channel: HuaweiDataChannel) throws -> [[String: Any]] {
        let response = try channel.request(
            serviceID: 0x27,
            commandID: 0x02,
            payload: HuaweiTLV.encode([(0x01, Data()), (0x06, Data([0x03]))])
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "27/02")
        var faces: [[String: Any]] = []
        for container in try HuaweiDataEncoding.nested(tlv, tag: 0x81) {
            for item in try HuaweiDataEncoding.nested(container, tag: 0x82) {
                var face: [String: Any] = [:]
                if let value = item.firstValue(for: 0x03) { face["fileName"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x04) { face["version"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x05), let type = HuaweiDataEncoding.int(value) {
                    face["type"] = type
                    face["flags"] = typeFlags.filter { type & Int($0.bit) != 0 }.map(\.name)
                }
                if let value = item.firstValue(for: 0x07) { face["expandedType"] = HuaweiDataEncoding.int(value) }
                faces.append(face)
            }
        }
        return faces
    }

    static func names(using channel: HuaweiDataChannel, faces: [[String: Any]]) throws -> [String: String] {
        let entries = faces.compactMap { $0["fileName"] as? String }.map { fileName in
            HuaweiTLV.encode([(0x83, HuaweiTLV.encode([(0x04, Data(fileName.utf8))]))])
        }.reduce(Data(), +)
        let payload = HuaweiTLV.encode([
            (0x01, Data([0x01])),
            (0x82, entries),
        ])
        let response = try channel.request(serviceID: 0x27, commandID: 0x06, payload: payload)
        let tlv = try HuaweiTLV.parse(response.payload)
        var names: [String: String] = [:]
        for container in try HuaweiDataEncoding.nested(tlv, tag: 0x82) {
            for item in try HuaweiDataEncoding.nested(container, tag: 0x83) {
                guard let file = item.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.string) else { continue }
                names[file] = item.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.string) ?? ""
            }
        }
        return names
    }
}

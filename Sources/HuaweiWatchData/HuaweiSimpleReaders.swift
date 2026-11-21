import Foundation
import HuaweiWatchCore

/// App service `0x2A`: device parameters (`2A/06`) and installed app list (`2A/03`).
public enum HuaweiAppReader {
    public static func read(using channel: HuaweiDataChannel) throws -> [String: Any] {
        var result: [String: Any] = [:]
        do {
            result["parameters"] = try parameters(using: channel)
        } catch {
            result["parametersError"] = error.localizedDescription
        }
        result["apps"] = try installed(using: channel)
        return result
    }

    static func parameters(using channel: HuaweiDataChannel) throws -> [String: Any] {
        let response = try channel.request(serviceID: 0x2a, commandID: 0x06, payload: HuaweiTLV.encodeEmptyTags([0x81]))
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "2A/06")
        guard let outer = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first,
              let item = try HuaweiDataEncoding.nested(outer, tag: 0x82).first else {
            throw HuaweiDataError.malformed("2A/06 response has no 0x81/0x82 container")
        }
        var result: [String: Any] = [:]
        if let value = item.firstValue(for: 0x03) { result["type"] = HuaweiDataEncoding.int(value) }
        if let value = item.firstValue(for: 0x04) { result["osApiLevel"] = HuaweiDataEncoding.int(value) }
        if let value = item.firstValue(for: 0x05) { result["osVersion"] = HuaweiDataEncoding.string(value) }
        if let value = item.firstValue(for: 0x06) { result["screenShape"] = HuaweiDataEncoding.string(value) }
        if let value = item.firstValue(for: 0x07) { result["width"] = HuaweiDataEncoding.int(value) }
        if let value = item.firstValue(for: 0x08) { result["height"] = HuaweiDataEncoding.int(value) }
        if let value = item.firstValue(for: 0x09) { result["buildLevel"] = HuaweiDataEncoding.int(value) }
        if let value = item.firstValue(for: 0x0a) { result["buildType"] = HuaweiDataEncoding.string(value) }
        return result
    }

    static func installed(using channel: HuaweiDataChannel) throws -> [[String: Any]] {
        let response = try channel.request(serviceID: 0x2a, commandID: 0x03, payload: HuaweiTLV.encodeEmptyTags([0x81]))
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "2A/03")
        var apps: [[String: Any]] = []
        for container in try HuaweiDataEncoding.nested(tlv, tag: 0x81) {
            for item in try HuaweiDataEncoding.nested(container, tag: 0x82) {
                var app: [String: Any] = [:]
                if let value = item.firstValue(for: 0x03) { app["package"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x04) { app["version"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x05) { app["size"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x06) { app["name"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x07) { app["installTime"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x09) { app["versionCode"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x0d) { app["packageType"] = HuaweiDataEncoding.int(value) }
                apps.append(app)
            }
        }
        return apps
    }
}

/// Contacts service `0x03`: the watch only exposes its contact capacity (`03/02`).
public enum HuaweiContactsReader {
    public static func read(using channel: HuaweiDataChannel, capabilities: HuaweiCapabilities) throws -> [String: Any] {
        guard capabilities.supports(0x02, in: 0x03) else { throw HuaweiDataError.unsupported("03/02 contact capacity") }
        let response = try channel.request(
            serviceID: 0x03,
            commandID: 0x02,
            payload: HuaweiTLV.encode([(0x01, Data()), (0x02, Data())])
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "03/02")
        var result: [String: Any] = [:]
        if let value = tlv.firstValue(for: 0x01) { result["maxContacts"] = HuaweiDataEncoding.int(value) }
        return result
    }
}

/// Music service `0x25`: what the watch stores locally. Track list is paged by frame index.
/// Gadgetbridge caps the list at 250 when expanded capability bit 122 (`supportsMoreMusic`) is set.
public enum HuaweiMusicReader {
    public static func read(using channel: HuaweiDataChannel, capabilities: HuaweiCapabilities? = nil) throws -> [String: Any] {
        var result: [String: Any] = [:]
        let info = try infoParams(using: channel)
        result["capabilities"] = info.capabilities
        let frameCount = info.frameCount
        let cap = capabilities?.hasExpandedCapability(122) == true ? 250 : frameCount
        let limit = min(frameCount, cap, 2_000)
        var tracks: [[String: Any]] = []
        var frame = 0
        var endFrame = 65_535
        while frame < limit {
            let page = try list(using: channel, frame: frame, endIndex: endFrame)
            for item in page.items { tracks.append(item) }
            if page.items.count == 2, let second = page.items[1]["index"] as? Int { endFrame = second }
            frame += 1
        }
        result["frameCount"] = frameCount
        result["tracks"] = tracks
        result["playlists"] = try playlists(using: channel, maxRecords: 100)
        return result
    }

    static func infoParams(using channel: HuaweiDataChannel) throws -> (frameCount: Int, capabilities: [String: Any]) {
        let response = try channel.request(
            serviceID: 0x25,
            commandID: 0x04,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03])
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "25/04")
        var capabilities: [String: Any] = [:]
        if let value = tlv.firstValue(for: 0x02) { capabilities["availableSpace"] = HuaweiDataEncoding.int(value) }
        if let value = tlv.firstValue(for: 0x03) {
            capabilities["formatBits"] = value.map { Int($0) }
            let names = ["mp3", "aac", "wav", "flac"]
            capabilities["formats"] = (0..<min(8, value.count * 8)).compactMap { bit in
                value[bit / 8] & (1 << (bit % 8)) != 0 ? (bit < names.count ? names[bit] : "bit\(bit)") : nil
            }
        }
        if let value = tlv.firstValue(for: 0x04) { capabilities["maxMusicCount"] = HuaweiDataEncoding.int(value) }
        if let value = tlv.firstValue(for: 0x05) { capabilities["currentMusicCount"] = HuaweiDataEncoding.int(value) }
        let frameCount = tlv.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.int) ?? 0
        return (frameCount, capabilities)
    }

    static func list(using channel: HuaweiDataChannel, frame: Int, endIndex: Int) throws -> (items: [[String: Any]], endIndex: Int) {
        let response = try channel.request(
            serviceID: 0x25,
            commandID: 0x05,
            payload: HuaweiTLV.encode([
                (0x01, HuaweiDataEncoding.bigEndian(UInt16(frame), width: 2)),
                (0x04, HuaweiDataEncoding.bigEndian(UInt16(endIndex), width: 2)),
            ])
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "25/05")
        var items: [[String: Any]] = []
        for container in try HuaweiDataEncoding.nested(tlv, tag: 0x82) {
            for item in try HuaweiDataEncoding.nested(container, tag: 0x83) {
                var track: [String: Any] = [:]
                if let value = item.firstValue(for: 0x04) { track["index"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x05) { track["title"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x06) { track["artist"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x07) { track["file"] = HuaweiDataEncoding.string(value) }
                items.append(track)
            }
        }
        let end = tlv.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int) ?? endIndex
        return (items, end)
    }

    static func playlists(using channel: HuaweiDataChannel, maxRecords: Int) throws -> [[String: Any]] {
        let response = try channel.request(serviceID: 0x25, commandID: 0x06, payload: HuaweiTLV.encodeEmptyTags([0x01]))
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "25/06")
        var result: [[String: Any]] = []
        for container in try HuaweiDataEncoding.nested(tlv, tag: 0x81) {
            for item in try HuaweiDataEncoding.nested(container, tag: 0x82) {
                var playlist: [String: Any] = [:]
                if let value = item.firstValue(for: 0x03) { playlist["id"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x04) { playlist["name"] = HuaweiDataEncoding.string(value) }
                if let value = item.firstValue(for: 0x05) { playlist["frameCount"] = HuaweiDataEncoding.int(value) }
                result.append(playlist)
            }
        }
        return Array(result.prefix(maxRecords))
    }
}

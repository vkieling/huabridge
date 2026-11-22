import Foundation
import HuaweiWatchCore

/// Read-only DeviceConfig (`01`) requests: product information, battery, file-sync flags and the
/// wear/connect status. Mirrors `DeviceConfig.java` in Gadgetbridge.
public enum HuaweiDeviceReader {
    /// Everything Gadgetbridge reads from the DeviceConfig service, each part individually.
    public static func read(using channel: HuaweiDataChannel, capabilities: HuaweiCapabilities) -> [String: Any] {
        var result: [String: Any] = [:]
        func attempt(_ key: String, _ body: () throws -> Any) {
            do { result[key] = try body() } catch { result["\(key)Error"] = error.localizedDescription }
        }
        attempt("productInformation") { try productInformation(using: channel) }
        attempt("battery") { try battery(using: channel) }
        if capabilities.supports(0x31, in: 0x01) {
            attempt("settingRelated") { try settingRelated(using: channel) }
        }
        if capabilities.supports(0x3d, in: 0x01) {
            attempt("wearStatus") { try wearStatus(using: channel) }
        }
        if capabilities.supports(0x35, in: 0x01) {
            attempt("connectStatus") { try connectStatus(using: channel) }
        }
        return result
    }

    public static func productInformation(using channel: HuaweiDataChannel) throws -> [String: Any] {
        // Gadgetbridge sends ProductInfo unencrypted and expects an unencrypted reply.
        let response = try channel.request(
            serviceID: 0x01,
            commandID: 0x07,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x07, 0x09, 0x0a, 0x11, 0x12, 0x16, 0x1a, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23]),
            encrypted: true
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        var result: [String: Any] = [:]
        if let value = tlv.firstValue(for: 0x7f), let code = HuaweiDataEncoding.int(value) {
            result["errorCode"] = String(format: "0x%08x", code)
            return result
        }
        if let value = tlv.firstValue(for: 0x03) { result["hardwareVersion"] = HuaweiDataEncoding.string(value) }
        if let value = tlv.firstValue(for: 0x07) { result["softwareVersion"] = HuaweiDataEncoding.string(value) }
        if let value = tlv.firstValue(for: 0x09) { result["serialNumber"] = HuaweiDataEncoding.string(value) }
        if let value = tlv.firstValue(for: 0x0a) { result["productModel"] = HuaweiDataEncoding.string(value)?.trimmingCharacters(in: .whitespacesAndNewlines) }
        if let value = tlv.firstValue(for: 0x0f) { result["packageName"] = HuaweiDataEncoding.string(value) }
        if let value = tlv.firstValue(for: 0x11) { result["deviceName"] = HuaweiDataEncoding.string(value) }
        if let value = tlv.firstValue(for: 0x14), let code = HuaweiDataEncoding.int(value) { result["regionCode"] = code }
        if let value = tlv.firstValue(for: 0x27), let length = HuaweiDataEncoding.int(value) { result["otaSignatureLength"] = length }
        return result
    }

    public static func battery(using channel: HuaweiDataChannel) throws -> [String: Any] {
        // Gadgetbridge sends BatteryLevel unencrypted and expects an unencrypted reply.
        let response = try channel.request(
            serviceID: 0x01,
            commandID: 0x08,
            payload: HuaweiTLV.encodeEmptyTags([0x01]),
            encrypted: true
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        var result: [String: Any] = [:]
        if let value = tlv.firstValue(for: 0x7f), let code = HuaweiDataEncoding.int(value) {
            result["errorCode"] = String(format: "0x%08x", code)
            return result
        }
        if let value = tlv.firstValue(for: 0x01), let level = HuaweiDataEncoding.int(value) { result["level"] = level }
        if let value = tlv.firstValue(for: 0x02) { result["componentLevels"] = value.map { Int($0) } }
        if let value = tlv.firstValue(for: 0x03) { result["componentStatus"] = value.map { Int($0) } }
        return result
    }

    public static func settingRelated(using channel: HuaweiDataChannel) throws -> [String: Any] {
        let response = try channel.request(
            serviceID: 0x01,
            commandID: 0x31,
            payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04, 0x05, 0x06])
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "01/31")
        var result: [String: Any] = [:]
        if let value = tlv.firstValue(for: 0x02), let flags = HuaweiDataEncoding.int(value) {
            result["truSleepNewSync"] = (flags & 0x02) != 0
            result["rriNewSync"] = (flags & 0x04) != 0
            result["gpsNewSync"] = (flags & 0x08) != 0
            result["raw"] = flags
        }
        if let value = tlv.firstValue(for: 0x03) { result["smartWatchVersion"] = HuaweiDataEncoding.string(value) }
        return result
    }

    /// Gadgetbridge does not decode either reply yet; the raw TLV tags are reported.
    public static func wearStatus(using channel: HuaweiDataChannel) throws -> [String: Any] {
        let response = try channel.request(serviceID: 0x01, commandID: 0x3d, payload: HuaweiTLV.encodeEmptyTags([0x01]))
        return ["tlv": describe(try HuaweiTLV.parse(response.payload))]
    }

    public static func connectStatus(using channel: HuaweiDataChannel) throws -> [String: Any] {
        let response = try channel.request(serviceID: 0x01, commandID: 0x35, payload: HuaweiTLV.encode([(0x01, Data([0x01]))]))
        return ["tlv": describe(try HuaweiTLV.parse(response.payload))]
    }

    /// Small, privacy-safe view of a TLV: tag, length and a numeric value when it fits.
    static func describe(_ tlv: HuaweiTLV) -> [[String: Any]] {
        tlv.values.map { field in
            var entry: [String: Any] = ["tag": String(format: "0x%02x", field.tag), "length": field.value.count]
            if field.value.count <= 4, let number = HuaweiDataEncoding.int(field.value) { entry["value"] = number }
            return entry
        }
    }
}

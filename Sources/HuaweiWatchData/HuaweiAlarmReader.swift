import Foundation
import HuaweiWatchCore

/// Alarms service `0x08`: event alarms (`08/03`) and the smart alarm (`08/04`).
public enum HuaweiAlarmReader {
    public static func read(using channel: HuaweiDataChannel, capabilities: HuaweiCapabilities) throws -> [String: Any] {
        guard capabilities.supportsService(0x08) else { throw HuaweiDataError.unsupported("alarm service 0x08") }
        var result: [String: Any] = [:]
        if capabilities.supports(0x03, in: 0x08) {
            result["eventAlarms"] = try eventAlarms(using: channel)
        }
        if capabilities.supports(0x04, in: 0x08) {
            result["smartAlarm"] = try smartAlarm(using: channel)
        }
        return result
    }

    static func eventAlarms(using channel: HuaweiDataChannel) throws -> [[String: Any]] {
        let response = try channel.request(serviceID: 0x08, commandID: 0x03, payload: HuaweiTLV.encodeEmptyTags([0x01]))
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "08/03")
        var alarms: [[String: Any]] = []
        for container in try HuaweiDataEncoding.nested(tlv, tag: 0x81) {
            for item in try HuaweiDataEncoding.nested(container, tag: 0x82) {
                var alarm: [String: Any] = [:]
                if let value = item.firstValue(for: 0x03) { alarm["index"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x04) { alarm["enabled"] = HuaweiDataEncoding.bool(value) }
                if let value = item.firstValue(for: 0x05), let time = HuaweiDataEncoding.int(value) {
                    alarm["hour"] = (time >> 8) & 0xff
                    alarm["minute"] = time & 0xff
                }
                if let value = item.firstValue(for: 0x06) { alarm["repeat"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x07) { alarm["name"] = HuaweiDataEncoding.string(value) }
                alarms.append(alarm)
            }
        }
        return alarms
    }

    static func smartAlarm(using channel: HuaweiDataChannel) throws -> [String: Any]? {
        let response = try channel.request(serviceID: 0x08, commandID: 0x04, payload: HuaweiTLV.encodeEmptyTags([0x01]))
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "08/04")
        guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first,
              let item = try HuaweiDataEncoding.nested(container, tag: 0x82).first else { return nil }
        var alarm: [String: Any] = [:]
        if let value = item.firstValue(for: 0x04) { alarm["enabled"] = HuaweiDataEncoding.bool(value) }
        if let value = item.firstValue(for: 0x05), let time = HuaweiDataEncoding.int(value) {
            alarm["hour"] = (time >> 8) & 0xff
            alarm["minute"] = time & 0xff
        }
        if let value = item.firstValue(for: 0x06) { alarm["repeat"] = HuaweiDataEncoding.int(value) }
        if let value = item.firstValue(for: 0x07) { alarm["aheadMinutes"] = HuaweiDataEncoding.int(value) }
        return alarm
    }
}

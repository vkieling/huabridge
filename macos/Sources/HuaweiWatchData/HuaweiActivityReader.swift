import Foundation
import HuaweiWatchCore

/// Fitness service `0x07`: daily totals, per-minute activity samples and basic sleep periods.
/// Mirrors `FitnessData.java` and `HuaweiSupportProvider.fetchActivityData`.
public enum HuaweiActivityReader {
    /// Daily totals plus the per-minute activity records in the requested window.
    public static func read(using channel: HuaweiDataChannel, options: HuaweiFetchOptions) throws -> [String: Any] {
        var result: [String: Any] = [
            "since": HuaweiDataEncoding.iso(Int(options.since.timeIntervalSince1970)),
            "until": HuaweiDataEncoding.iso(Int(options.until.timeIntervalSince1970)),
        ]
        do { result["totals"] = try totals(using: channel) } catch { result["totalsError"] = error.localizedDescription }
        let count = try stepRecordCount(using: channel, since: options.since, until: options.until)
        result["recordCount"] = count
        result["recordsTruncated"] = count > options.maxRecords
        let used = min(count, options.maxRecords)
        result["records"] = try stepRecords(using: channel, count: used, maxRecords: options.maxRecords, progress: options.progress)
        return result
    }

    /// Basic sleep periods (`07/0C`/`07/0D`). TruSleep files are read by the `files` area.
    public static func readSleep(using channel: HuaweiDataChannel, options: HuaweiFetchOptions) throws -> [String: Any] {
        var result: [String: Any] = [
            "since": HuaweiDataEncoding.iso(Int(options.since.timeIntervalSince1970)),
            "until": HuaweiDataEncoding.iso(Int(options.until.timeIntervalSince1970)),
        ]
        let count = try sleepRecordCount(using: channel, since: options.since, until: options.until)
        result["recordCount"] = count
        result["recordsTruncated"] = count > options.maxRecords
        let used = min(count, options.maxRecords)
        let records = try sleepRecords(using: channel, count: used, maxRecords: options.maxRecords, progress: options.progress)
        result["records"] = records
        result["periods"] = records.flatMap { $0["periods"] as? [[String: Any]] ?? [] }
        return result
    }

    /// `07/03` total steps/calories/distance for the current day.
    public static func totals(using channel: HuaweiDataChannel) throws -> [String: Any] {
        let response = try channel.request(serviceID: 0x07, commandID: 0x03, payload: HuaweiTLV.encodeEmptyTags([0x01]))
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "07/03")
        var steps = 0, calories = 0, distance = 0
        for container in try HuaweiDataEncoding.nested(tlv, tag: 0x81) {
            for item in try HuaweiDataEncoding.nested(container, tag: 0x83) {
                if let value = item.firstValue(for: 0x05), let number = HuaweiDataEncoding.int(value) { steps += number }
                if let value = item.firstValue(for: 0x06), let number = HuaweiDataEncoding.int(value) { calories += number }
                if let value = item.firstValue(for: 0x07), let number = HuaweiDataEncoding.int(value) { distance += number }
            }
        }
        return ["steps": steps, "calories": calories, "distanceMeters": distance]
    }

    /// `07/0A`: how many per-minute step records the watch holds in a window.
    public static func stepRecordCount(using channel: HuaweiDataChannel, since: Date, until: Date) throws -> Int {
        try recordCount(using: channel, command: 0x0a, request: "07/0A", since: since, until: until)
    }

    /// `07/0C`: how many sleep records the watch holds in a window.
    public static func sleepRecordCount(using channel: HuaweiDataChannel, since: Date, until: Date) throws -> Int {
        try recordCount(using: channel, command: 0x0c, request: "07/0C", since: since, until: until)
    }

    private static func recordCount(
        using channel: HuaweiDataChannel,
        command: UInt8,
        request: String,
        since: Date,
        until: Date
    ) throws -> Int {
        let payload = HuaweiTLV.encode([
            (0x81, Data()),
            (0x03, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(since), width: 4)),
            (0x04, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(until), width: 4)),
        ])
        let response = try channel.request(serviceID: 0x07, commandID: command, payload: payload)
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: request)
        guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first,
              let value = container.firstValue(for: 0x02),
              let count = HuaweiDataEncoding.int(value) else {
            throw HuaweiDataError.malformed("\(request) response has no record count")
        }
        return count
    }

    /// `07/0B` for each index. Returns the watch's raw grouping plus per-minute decoded samples.
    public static func stepRecords(
        using channel: HuaweiDataChannel,
        count: Int,
        maxRecords: Int,
        progress: (String) -> Void = { _ in }
    ) throws -> [[String: Any]] {
        var records: [[String: Any]] = []
        for index in 0..<min(count, maxRecords) {
            progress("step record \(index + 1)/\(min(count, maxRecords))")
            let response = try channel.request(
                serviceID: 0x07,
                commandID: 0x0b,
                payload: HuaweiDataEncoding.container(0x81, [(0x02, HuaweiDataEncoding.bigEndian(UInt16(index), width: 2))])
            )
            let tlv = try HuaweiTLV.parse(response.payload)
            try HuaweiDataEncoding.checkError(tlv, request: "07/0B")
            guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first else {
                throw HuaweiDataError.malformed("07/0B response has no 0x81 container")
            }
            let number = container.firstValue(for: 0x02).flatMap(HuaweiDataEncoding.int)
            let base = container.firstValue(for: 0x03).flatMap(HuaweiDataEncoding.int) ?? 0
            var samples: [[String: Any]] = []
            for sub in try HuaweiDataEncoding.nested(container, tag: 0x84) {
                guard let offset = sub.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.int),
                      let data = sub.firstValue(for: 0x06) else { continue }
                var sample: [String: Any] = ["t": base + 60 * offset]
                decodeStepSample(data, into: &sample)
                samples.append(sample)
            }
            records.append([
                "index": number ?? index,
                "baseTimestamp": base,
                "samples": samples,
            ])
        }
        return records
    }

    /// Decodes the per-minute bitmap documented in `FitnessData.StepResponse.parseData`.
    static func decodeStepSample(_ data: Data, into sample: inout [String: Any]) {
        let bytes = [UInt8](data)
        guard !bytes.isEmpty else { return }
        var i = 0
        let bitmap1 = bytes[i]; i += 1
        let bitmap2: UInt8 = (bitmap1 & 0x80) != 0 && bytes.count > i ? bytes[i] : 0
        if (bitmap1 & 0x80) != 0 && bytes.count > i { i += 1 }

        func take(_ width: Int) -> Int? {
            guard bytes.count >= i + width else { return nil }
            defer { i += width }
            var value = 0
            for byte in bytes[i..<(i + width)] { value = (value << 8) | Int(byte) }
            return value
        }

        var bit: UInt8 = 0x01
        while bit != 0x80 {
            if (bitmap1 & bit) != 0 {
                let width = (bit == 0x20 || bit == 0x40) ? 1 : 2
                guard let value = take(width) else { return }
                switch bit {
                case 0x02: sample["steps"] = value
                case 0x04:
                    // The Fit 4 stores millicalories here (13 680 for a 12 km/h minute is
                    // 13.68 kcal; resting minutes are ~1 000). Gadgetbridge records the raw number.
                    sample["kcal"] = Double(value) / 1_000
                    sample["kcalRaw"] = value
                case 0x08: sample["m"] = value
                case 0x40: sample["hr"] = value
                default: break
                }
            }
            bit <<= 1
        }
        if bitmap2 != 0 {
            var second: UInt8 = 0x01
            while second != 0x80 {
                if (bitmap2 & second) != 0 {
                    guard let value = take(1) else { return }
                    if second == 0x01 { sample["spo2"] = value }
                    if second == 0x02 { sample["rhr"] = value }
                }
                second <<= 1
            }
        }
    }

    /// Gadgetbridge names 0x06/0x07 only. This firmware also uses 1/2/3/5, whose meaning is not
    /// documented upstream, so those keep their numeric code in `typeCode`.
    public static let sleepTypes: [UInt8: String] = [0x06: "light", 0x07: "deep"]

    /// `07/0D` for each index: one entry per watch record with its periods.
    public static func sleepRecords(
        using channel: HuaweiDataChannel,
        count: Int,
        maxRecords: Int,
        progress: (String) -> Void = { _ in }
    ) throws -> [[String: Any]] {
        var records: [[String: Any]] = []
        for index in 0..<min(count, maxRecords) {
            progress("sleep record \(index + 1)/\(min(count, maxRecords))")
            let response = try channel.request(
                serviceID: 0x07,
                commandID: 0x0d,
                payload: HuaweiDataEncoding.container(0x81, [(0x02, HuaweiDataEncoding.bigEndian(UInt16(index), width: 2))])
            )
            let tlv = try HuaweiTLV.parse(response.payload)
            try HuaweiDataEncoding.checkError(tlv, request: "07/0D")
            guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first else {
                throw HuaweiDataError.malformed("07/0D response has no 0x81 container")
            }
            records.append([
                "index": index,
                "periods": parseSleepContainer(container),
            ])
        }
        return records
    }

    /// Decodes `0x83` sub-containers of a `07/0D` reply (also used by the offline tests).
    static func parseSleepContainer(_ container: HuaweiTLV) -> [[String: Any]] {
        var periods: [[String: Any]] = []
        do {
            for sub in try HuaweiDataEncoding.nested(container, tag: 0x83) {
                guard let type = sub.firstValue(for: 0x04).flatMap({ HuaweiDataEncoding.int($0) }),
                      let raw = sub.firstValue(for: 0x05),
                      raw.count == 6,
                      let start = HuaweiDataEncoding.int(raw.prefix(4)),
                      let minutes = HuaweiDataEncoding.int(raw.suffix(2)) else { continue }
                var period: [String: Any] = [
                    "type": sleepTypes[UInt8(type)] ?? "unknown",
                    "typeCode": type,
                    "start": start,
                    "startISO": HuaweiDataEncoding.iso(start),
                    "minutes": minutes,
                    "end": start + minutes * 60,
                ]
                period["endISO"] = HuaweiDataEncoding.iso(start + minutes * 60)
                periods.append(period)
            }
        } catch {
            return periods
        }
        return periods
    }
}

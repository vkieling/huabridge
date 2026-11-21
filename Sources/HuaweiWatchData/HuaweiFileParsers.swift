import Foundation
import HuaweiWatchCore

/// Parsers for the raw files the watch sends. Ported from Gadgetbridge's `Huawei*Parser` classes;
/// anything Gadgetbridge leaves unknown is emitted as `raw` rather than guessed.
public enum HuaweiFileParsers {
    // MARK: - sequence_data (TruSleep dictionary sync)

    public struct SequenceHeader {
        public let dataSize: Int
        public let dictID: Int
        public let fileType: Int
        public let fileVersion: Int
        public let extra: Data
    }

    public struct SequenceRecord {
        public let start: Int
        public let end: Int
        public let dataVersion: Int
        public let summaryType: Int
        public let summary: Data
        public let details: Data
    }

    /// Big-endian header `[dataSize u32][dictId u32][fileType u16][fileVersion u16][20 bytes]`,
    /// then records `[start u32][end u32][dataVersion u8][summaryType u8][summaryLen u16]
    /// [detailLen u32][16 bytes][summary][details]`.
    public static func parseSequence(_ data: Data) throws -> (header: SequenceHeader, records: [SequenceRecord]) {
        let bytes = [UInt8](data)
        guard bytes.count >= 32 else { throw HuaweiDataError.malformed("sequence file is shorter than its header") }
        let header = SequenceHeader(
            dataSize: int(bytes, 0, 4),
            dictID: int(bytes, 4, 4),
            fileType: int(bytes, 8, 2),
            fileVersion: int(bytes, 10, 2),
            extra: Data(bytes[12..<32])
        )
        var offset = 32
        var records: [SequenceRecord] = []
        while bytes.count - offset >= 32 {
            let start = int(bytes, offset, 4)
            let end = int(bytes, offset + 4, 4)
            let dataVersion = int(bytes, offset + 8, 1)
            let summaryType = int(bytes, offset + 9, 1)
            let summaryLength = int(bytes, offset + 10, 2)
            let detailLength = int(bytes, offset + 12, 4)
            offset += 32
            var summary = Data()
            if dataVersion == 1 && summaryLength > 0 {
                guard bytes.count - offset >= summaryLength else { break }
                summary = Data(bytes[offset..<(offset + summaryLength)])
                offset += summaryLength
            }
            var details = Data()
            if detailLength > 0 && detailLength <= 20 * 1024 * 1024 {
                guard bytes.count - offset >= detailLength else { break }
                details = Data(bytes[offset..<(offset + detailLength)])
                offset += detailLength
            }
            records.append(SequenceRecord(
                start: start, end: end, dataVersion: dataVersion, summaryType: summaryType,
                summary: summary, details: details
            ))
        }
        return (header, records)
    }

    /// Two nested levels of container tags (`tag & 0x80`), then `03` dictId / `04` dataType /
    /// `05` value, exactly like `HuaweiSequenceDataParserBase.parseTLVData`.
    public static func parseSequenceSummary(_ summary: Data) throws -> [(dictID: Int, dataType: Int, value: Data)] {
        var result: [(Int, Int, Data)] = []
        let outer = try HuaweiTLV.parse(summary)
        for container in outer.values where container.tag & 0x80 != 0 {
            guard let inner = try? HuaweiTLV.parse(container.value) else { continue }
            for item in inner.values where item.tag & 0x80 != 0 {
                guard let fields = try? HuaweiTLV.parse(item.value),
                      let dict = fields.firstValue(for: 0x03).flatMap(HuaweiDataEncoding.int),
                      let type = fields.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int),
                      let value = fields.firstValue(for: 0x05) else { continue }
                result.append((dict, type, value))
            }
        }
        return result
    }

    /// `HuaweiSequenceDataParserBase.getValueAsLong`: 1/2/4 = int, 3 = long, 5 = string,
    /// 6 = double bits. `0xBF800000` is treated as missing (the watch uses float -1).
    public static func sequenceValue(type: Int, value: Data) -> Any? {
        if value == Data([0xbf, 0x80, 0x00, 0x00]) { return nil }
        switch type {
        case 1, 2, 4:
            return HuaweiDataEncoding.int(value)
        case 3:
            return HuaweiDataEncoding.int(value)
        case 5:
            return HuaweiDataEncoding.string(value)
        case 6:
            return HuaweiDataEncoding.double(value)
        default:
            return nil
        }
    }

    /// Dictionary 700013 (sleep details) field names, from `HuaweiTrueSleepSequenceDataParser`.
    public static let sleepDictionaryNames: [Int: String] = [
        700013686: "fallAsleepTime", 700013298: "bedTime", 700013973: "risingTime",
        700013156: "wakeupTime", 700013786: "validData", 700013254: "sleepDataQuality",
        700013679: "deepPart", 700013721: "snoreFreq", 700013245: "sleepScore",
        700013713: "sleepLatency", 700013232: "sleepEfficiency", 700013436: "minHeartRate",
        700013502: "maxHeartRate", 700013340: "minOxygenSaturation", 700013026: "maxOxygenSaturation",
        700013646: "minBreathRate", 700013492: "maxBreathRate", 700013824: "hrvDayToBaseline",
        700013355: "maxHrvBaseline", 700013305: "minHrvBaseline", 700013878: "avgHrv",
        700013236: "breathRateDayToBaseline", 700013225: "maxBreathRateBaseline",
        700013839: "minBreathRateBaseline", 700013886: "avgBreathRate",
        700013718: "oxygenSaturationDayToBaseline", 700013227: "maxOxygenSaturationBaseline",
        700013633: "minOxygenSaturationBaseline", 700013468: "avgOxygenSaturation",
        700013810: "heartRateDayToBaseline", 700013841: "maxHeartRateBaseline",
        700013722: "minHeartRateBaseline", 700013580: "avgHeartRate", 700013759: "rdi",
        700013635: "wakeCount", 700013670: "turnOverCount", 700013821: "prepareSleepTime",
        700013925: "wakeUpFeeling", 700013697: "sleepVersion",
    ]

    /// Sleep summary dictionaries → named values, plus raw dictionary ids for anything unknown.
    public static func sleepSummary(_ summary: Data) throws -> [String: Any] {
        var result: [String: Any] = [:]
        var unknown: [String: Any] = [:]
        for entry in try parseSequenceSummary(summary) {
            guard let value = sequenceValue(type: entry.dataType, value: entry.value) else { continue }
            if let name = sleepDictionaryNames[entry.dictID] {
                result[name] = value
            } else {
                unknown[String(entry.dictID)] = value
            }
        }
        if !unknown.isEmpty { result["unmapped"] = unknown }
        // Gadgetbridge's correctSummary: invalid data means the times/scores are placeholders.
        if let valid = result["validData"] as? Int, valid < 0 {
            result["bedTime"] = 0
            result["risingTime"] = 0
            for key in ["sleepScore", "sleepDataQuality", "deepPart", "snoreFreq", "sleepEfficiency", "sleepLatency", "prepareSleepTime"] {
                result[key] = -1
            }
        }
        for key in ["fallAsleepTime", "bedTime", "risingTime", "wakeupTime", "prepareSleepTime"] {
            if let seconds = result[key] as? Int, seconds > 0 {
                result[key + "ISO"] = HuaweiDataEncoding.iso(seconds)
            }
        }
        return result
    }

    /// Details are little-endian 4-byte records: `[durationSeconds u32][stage u8][3 bytes]`.
    /// Gadgetbridge expands them per minute; consecutive equal stages are merged here.
    public static func sleepStages(details: Data, start: Int) -> [[String: Any]] {
        let bytes = [UInt8](details)
        guard bytes.count % 4 == 0, !bytes.isEmpty else { return [] }
        var time = start
        var stages: [[String: Any]] = []
        var offset = 0
        // Each record is 8 bytes (4 duration + 1 stage + 3 reserved); Gadgetbridge checks only 4.
        while bytes.count - offset >= 8 {
            let duration = littleInt(bytes, offset, 4)
            let status = Int(bytes[offset + 4])
            offset += 8
            guard duration > 0, duration % 60 == 0, status != 0, duration / 60 <= 1_440 else { continue }
            let minutes = duration / 60
            if var last = stages.last, last["status"] as? Int == status,
               let lastStart = last["start"] as? Int, let lastMinutes = last["minutes"] as? Int,
               lastStart + lastMinutes * 60 == time {
                last["minutes"] = lastMinutes + minutes
                stages[stages.count - 1] = last
            } else {
                stages.append(["start": time, "minutes": minutes, "status": status])
            }
            time += duration
        }
        return stages.map { stage in
            var copy = stage
            if let start = stage["start"] as? Int { copy["startISO"] = HuaweiDataEncoding.iso(start) }
            return copy
        }
    }

    // MARK: - rrisqi_data.bin (stress)

    /// Big-endian header, then 66-byte entries from offset 48 when version == 3:
    /// `[start u32][end u32][algorithm u32][score u8][level u8][cFlag][type][accFlag][ppgFlag]
    /// [12 × float32 features]`.
    public static func parseStress(_ data: Data) -> [String: Any] {
        let bytes = [UInt8](data)
        guard bytes.count >= 48 else { return ["error": "stress file is shorter than its header"] }
        let version = int(bytes, 12, 2)
        var result: [String: Any] = [
            "version": version,
            "fileSize": int(bytes, 0, 8),
            "bitmap": int(bytes, 8, 2),
        ]
        guard version == 3 else {
            result["note"] = "only version 3 is parsed by Gadgetbridge"
            return result
        }
        var entries: [[String: Any]] = []
        var offset = 48
        while bytes.count - offset >= 66 {
            let start = int(bytes, offset, 4)
            let end = int(bytes, offset + 4, 4)
            let algorithm = int(bytes, offset + 8, 4)
            let score = Int(bytes[offset + 12])
            let level = Int(bytes[offset + 13])
            let cFlag = Int(bytes[offset + 14])
            let type = Int(bytes[offset + 15])
            let accFlag = Int(bytes[offset + 16])
            let ppgFlag = Int(bytes[offset + 17])
            var features: [Double] = []
            for index in 0..<12 {
                features.append(Double(littleFloat(bytes, offset + 18 + index * 4)))
            }
            if start != 0 && end != 0 {
                entries.append([
                    "start": start, "startISO": HuaweiDataEncoding.iso(start),
                    "end": end, "endISO": HuaweiDataEncoding.iso(end),
                    "algorithm": algorithm, "score": score, "level": level,
                    "cFlag": cFlag, "type": type, "accFlag": accFlag, "ppgFlag": ppgFlag,
                    "features": features,
                ])
            }
            offset += 66
        }
        result["entries"] = entries
        return result
    }

    // MARK: - ecg_analysis_data.bin

    /// Big-endian header (version must be 0), then records of
    /// `[start u32][end u32][dataLen u32][appVersion 32B][arrhythmiaType u32][avgHR u16][u16]
    /// [userSymptoms u32]` followed by `dataLen / 4` float32 samples.
    public static func parseECG(_ data: Data, includeSamples: Bool, maximumSamples: Int = 50_000) -> [String: Any] {
        let bytes = [UInt8](data)
        guard bytes.count >= 32 else { return ["error": "ECG file is shorter than its header"] }
        let version = int(bytes, 6, 2)
        let packageLength = Int(bytes[8])
        guard version == 0 else { return ["version": version, "note": "unsupported ECG version"] }
        var offset = 9 + 23
        guard bytes.count >= offset + packageLength else { return ["error": "ECG package name is truncated"] }
        let packageName = String(decoding: bytes[offset..<(offset + packageLength)], as: UTF8.self)
        offset += packageLength
        var records: [[String: Any]] = []
        while bytes.count - offset >= 56 {
            let start = int(bytes, offset, 4)
            let end = int(bytes, offset + 4, 4)
            let length = int(bytes, offset + 8, 4)
            let appVersion = String(decoding: bytes[(offset + 12)..<(offset + 44)], as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let arrhythmia = int(bytes, offset + 44, 4)
            let averageHeartRate = int(bytes, offset + 48, 2)
            let symptoms = int(bytes, offset + 52, 4)
            offset += 56
            guard length > 0, length <= 2_400_000, bytes.count - offset >= length, length % 4 == 0 else { break }
            let sampleCount = length / 4
            var record: [String: Any] = [
                "start": start, "startISO": HuaweiDataEncoding.iso(start),
                "end": end, "endISO": HuaweiDataEncoding.iso(end),
                "appVersion": appVersion,
                "arrhythmiaType": arrhythmia,
                "averageHeartRate": averageHeartRate,
                "userSymptoms": symptoms,
                "sampleCount": sampleCount,
            ]
            if includeSamples {
                var samples: [Double] = []
                samples.reserveCapacity(min(sampleCount, maximumSamples))
                for index in 0..<min(sampleCount, maximumSamples) {
                    let value = Double(littleFloat(bytes, offset + index * 4))
                    samples.append(value.isNaN ? 0 : value)
                }
                record["samples"] = samples
                if sampleCount > maximumSamples { record["samplesTruncated"] = true }
            }
            records.append(record)
            offset += length
        }
        return ["version": version, "packageName": packageName, "records": records]
    }

    // MARK: - <workout>_gps.bin

    /// Little-endian: skip 0x20, fileType (bit 0x03 = altitude), base timestamp/lon/lat(/alt),
    /// then 15-byte (or 19-byte with altitude) deltas. Constants match `HuaweiGpsParser`.
    public static func parseGPS(_ data: Data) -> [String: Any] {
        let bytes = [UInt8](data)
        guard bytes.count > 0x20 else { return ["error": "GPS file is too short"] }
        let fileType = Int(bytes[0x20])
        let altitudeSupported = (fileType & 0x03) == 0x03
        let degreesToRadians = 0.017453292519943
        guard bytes.count >= 0x25 else { return ["error": "GPS header is truncated"] }
        var timestamp = littleSigned(bytes, 0x21, 4)
        guard bytes.count >= 0x2d else { return ["error": "GPS header is truncated"] }
        let lon0 = littleDouble(bytes, 0x25) * degreesToRadians
        let lat0 = littleDouble(bytes, 0x2d) * degreesToRadians
        var altitude: Double = 0
        if altitudeSupported {
            guard bytes.count >= 0x35 else { return ["error": "GPS header is truncated"] }
            altitude = littleDouble(bytes, 0x35)
        }
        var offset = altitudeSupported ? 70 : 62
        let recordSize = altitudeSupported ? 19 : 15
        guard bytes.count > offset else { return ["error": "GPS header is truncated"] }
        var lat = lat0
        var lon = lon0
        var points: [[String: Any]] = []
        while bytes.count - offset >= recordSize {
            let timeDelta = littleSigned(bytes, offset, 2)
            offset += 2
            offset += 2 // unknown / possible bearing
            let lonDelta = Double(littleFloat(bytes, offset))
            offset += 4
            let latDelta = Double(littleFloat(bytes, offset))
            offset += 4
            offset += 1 // unknown / possible accuracy
            offset += 1 // unknown / possible velocity
            let pause = bytes[offset] == 1
            offset += 1
            timestamp += timeDelta
            lat += latDelta
            lon += lonDelta
            var point: [String: Any] = [
                "t": timestamp,
                "latitude": (lat / 6_378_245.0 + lat0) / degreesToRadians,
                "longitude": (lon / 6_378_245.0 / cos(lat0) + lon0) / degreesToRadians,
                "pause": pause,
            ]
            if altitudeSupported, bytes.count - offset >= 4 {
                altitude = Double(littleSigned(bytes, offset, 2))
                offset += 2
                offset += 2
                point["altitude"] = altitude
            }
            points.append(point)
        }
        return ["altitudeSupported": altitudeSupported, "points": points]
    }

    // MARK: - <workout>_pdr.bin

    /// Little-endian: skip 0x20, timestamp, 2 bytes, then 6-byte records
    /// `[dt i16][yaw u16, 0.01°][distance u8, 0.1 m][quality u8]`.
    public static func parsePDR(_ data: Data) -> [String: Any] {
        let bytes = [UInt8](data)
        guard bytes.count > 0x26 else { return ["error": "PDR file is too short"] }
        var timestamp = littleSigned(bytes, 0x20, 4)
        var offset = 0x26
        var points: [[String: Any]] = []
        while bytes.count - offset >= 6 {
            let delta = littleSigned(bytes, offset, 2)
            let yaw = littleInt(bytes, offset + 2, 2)
            let distance = Int(bytes[offset + 4])
            let quality = Int(bytes[offset + 5])
            offset += 6
            timestamp += delta
            points.append([
                "t": timestamp,
                "yawDegrees": Double(yaw) * 0.01,
                "distanceMeters": Double(distance) * 0.1,
                "quality": quality,
            ])
        }
        return ["points": points]
    }

    // MARK: - byte helpers (Huawei files mix endianness per format)

    static func int(_ bytes: [UInt8], _ offset: Int, _ width: Int) -> Int {
        var value = 0
        for byte in bytes[offset..<(offset + width)] { value = (value << 8) | Int(byte) }
        return value
    }

    static func littleInt(_ bytes: [UInt8], _ offset: Int, _ width: Int) -> Int {
        var value = 0
        for index in 0..<width { value |= Int(bytes[offset + index]) << (8 * index) }
        return value
    }

    static func littleSigned(_ bytes: [UInt8], _ offset: Int, _ width: Int) -> Int {
        let raw = littleInt(bytes, offset, width)
        let signBit = 1 << (width * 8 - 1)
        return raw & signBit == 0 ? raw : raw - (signBit << 1)
    }

    static func littleFloat(_ bytes: [UInt8], _ offset: Int) -> Float {
        let bits = UInt32(truncatingIfNeeded: littleInt(bytes, offset, 4))
        return Float(bitPattern: bits)
    }

    static func littleDouble(_ bytes: [UInt8], _ offset: Int) -> Double {
        var value: UInt64 = 0
        for index in 0..<8 { value |= UInt64(bytes[offset + index]) << (8 * index) }
        return Double(bitPattern: value)
    }
}

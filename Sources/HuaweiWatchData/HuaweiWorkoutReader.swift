import Foundation
import HuaweiWatchCore

/// Workout service `0x17`, mirroring `HuaweiWorkoutSyncManager` and `Workout.java`:
/// `17/15` capability → `17/07` count → per workout `17/08` totals, `17/0A` samples,
/// `17/0C` pace, `17/14` SpO2 and `17/16` sections (laps). GPS/PDR files are fetched by the
/// `files` area.
public enum HuaweiWorkoutReader {
    public static let activityTypes: [UInt8: String] = [
        1: "running", 2: "walking", 3: "cycling", 4: "mountainHike", 5: "indoorRun",
        6: "poolSwim", 7: "indoorCycle", 8: "openWaterSwim", 11: "trailRun", 13: "indoorWalk",
        14: "hiking", 21: "jumpRope", 22: "freeDiving", 23: "apneaTraining", 24: "apneaTest",
        25: "scubaDiving", 128: "pingPong", 129: "badminton", 130: "tennis", 131: "soccer",
        132: "basketball", 133: "volleyball", 134: "elliptical", 135: "rowingMachine",
        136: "stepper", 137: "yoga", 138: "pilates", 139: "aerobics", 140: "strengthTraining",
        141: "spinning", 142: "airWalker", 143: "hiit", 145: "crossfit", 146: "functionalTraining",
        147: "physicalTraining", 148: "taekwondo", 149: "boxing", 150: "freeSparring",
        151: "karate", 152: "fencing", 153: "bellyDance", 154: "jazzDance", 155: "latinDance",
        156: "ballet", 157: "coreTraining", 158: "bodyCombat", 159: "kendo", 160: "horizontalBar",
        161: "parallelBars", 162: "streetDance", 163: "rollerSkating", 164: "martialArts",
        165: "plazaDancing", 166: "taiChi", 167: "dance", 168: "hulaHoop", 169: "frisbee",
        170: "darts", 171: "archery", 172: "horseRiding", 173: "laserTag", 174: "kiteFlying",
        175: "tugOfWar", 176: "swing", 177: "stairClimbing", 178: "obstacleRace",
        179: "billiardPool", 180: "bowling", 181: "shuttlecock", 182: "handball",
        183: "baseball", 184: "softball", 185: "cricket", 186: "rugby", 187: "beachSoccer",
        188: "beachVolleyball", 189: "gateball",
    ]

    public static func read(
        using channel: HuaweiDataChannel,
        capabilities: HuaweiCapabilities,
        options: HuaweiFetchOptions
    ) throws -> [String: Any] {
        guard capabilities.supportsService(0x17) else { throw HuaweiDataError.unsupported("workout service 0x17") }
        let newSteps = capabilities.supports(0x15, in: 0x17) ? try supportsNewSteps(using: channel) : false
        var result: [String: Any] = [
            "since": HuaweiDataEncoding.iso(Int(options.since.timeIntervalSince1970)),
            "until": HuaweiDataEncoding.iso(Int(options.until.timeIntervalSince1970)),
            "supportsNewStep": newSteps,
        ]
        let count = try count(using: channel, since: options.since, until: options.until)
        result["count"] = count
        result["workouts"] = try workouts(
            using: channel, count: count, newSteps: newSteps, options: options
        )
        return result
    }

    static func supportsNewSteps(using channel: HuaweiDataChannel) throws -> Bool {
        let response = try channel.request(serviceID: 0x17, commandID: 0x15, payload: HuaweiTLV.encodeEmptyTags([0x01]))
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "17/15")
        guard let value = tlv.firstValue(for: 0x01), let flags = HuaweiDataEncoding.int(value) else { return false }
        return (flags & 0x02) == 0x02
    }

    struct WorkoutNumbers {
        let number: Int
        let dataCount: Int
        let paceCount: Int
        let segmentsCount: Int
        let spO2Count: Int
        let sectionsCount: Int
        let hasTrajectories: Bool
        let diving: Bool
    }

    /// Gadgetbridge halves the window and retries (max depth 5) when the watch rejects a count.
    static func count(using channel: HuaweiDataChannel, since: Date, until: Date) throws -> Int {
        try count(using: channel, start: Int(since.timeIntervalSince1970), end: Int(until.timeIntervalSince1970), depth: 0)
    }

    private static func count(using channel: HuaweiDataChannel, start: Int, end: Int, depth: Int) throws -> Int {
        guard depth <= 5, end > start else { return 0 }
        let payload = HuaweiDataEncoding.container(0x81, [
            (0x03, HuaweiDataEncoding.bigEndian(UInt32(start), width: 4)),
            (0x04, HuaweiDataEncoding.bigEndian(UInt32(end), width: 4)),
        ])
        do {
            let response = try channel.request(serviceID: 0x17, commandID: 0x07, payload: payload)
            let tlv = try HuaweiTLV.parse(response.payload)
            // 0x0001E079 is the watch's "nothing in this window" result.
            if let error = tlv.firstValue(for: 0x7f).flatMap(HuaweiDataEncoding.int), error == 0x0001E079 {
                return 0
            }
            try HuaweiDataEncoding.checkError(tlv, request: "17/07")
            guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first else { return 0 }
            return container.firstValue(for: 0x02).flatMap(HuaweiDataEncoding.int) ?? 0
        } catch {
            let middle = start + (end - start) / 2
            let first = try count(using: channel, start: start, end: middle, depth: depth + 1)
            let second = try count(using: channel, start: middle, end: end, depth: depth + 1)
            return first + second
        }
    }

    static func numberList(using channel: HuaweiDataChannel, since: Date, until: Date) throws -> [WorkoutNumbers] {
        let payload = HuaweiDataEncoding.container(0x81, [
            (0x03, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(since), width: 4)),
            (0x04, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(until), width: 4)),
        ])
        let response = try channel.request(serviceID: 0x17, commandID: 0x07, payload: payload)
        let tlv = try HuaweiTLV.parse(response.payload)
        if let error = tlv.firstValue(for: 0x7f).flatMap(HuaweiDataEncoding.int), error == 0x0001E079 {
            return []
        }
        try HuaweiDataEncoding.checkError(tlv, request: "17/07")
        guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first else { return [] }
        var numbers: [WorkoutNumbers] = []
        for item in try HuaweiDataEncoding.nested(container, tag: 0x85) {
            guard let number = item.firstValue(for: 0x06).flatMap(HuaweiDataEncoding.int) else { continue }
            numbers.append(WorkoutNumbers(
                number: number,
                dataCount: item.firstValue(for: 0x07).flatMap(HuaweiDataEncoding.int) ?? 0,
                paceCount: item.firstValue(for: 0x08).flatMap(HuaweiDataEncoding.int) ?? 0,
                segmentsCount: item.firstValue(for: 0x09).flatMap(HuaweiDataEncoding.int) ?? 0,
                spO2Count: item.firstValue(for: 0x0c).flatMap(HuaweiDataEncoding.int) ?? 0,
                sectionsCount: item.firstValue(for: 0x0d).flatMap(HuaweiDataEncoding.int) ?? 0,
                hasTrajectories: (item.firstValue(for: 0x0e).flatMap(HuaweiDataEncoding.int) ?? 0) == 1,
                diving: (item.firstValue(for: 0x0f).flatMap(HuaweiDataEncoding.int) ?? 0) == 1
            ))
        }
        return numbers
    }

    static func workouts(
        using channel: HuaweiDataChannel,
        count: Int,
        newSteps: Bool,
        options: HuaweiFetchOptions
    ) throws -> [[String: Any]] {
        let numbers = try numberList(using: channel, since: options.since, until: options.until)
        var result: [[String: Any]] = []
        for (position, numbersForWorkout) in numbers.prefix(options.maxRecords).enumerated() {
            options.progress("workout \(position + 1)/\(min(count, options.maxRecords))")
            var workout: [String: Any] = ["number": numbersForWorkout.number]
            if let totals = try? totals(using: channel, number: numbersForWorkout.number) {
                workout["summary"] = totals
            } else {
                workout["summaryError"] = "17/08 failed"
            }
            workout["hasTrajectoryFile"] = numbersForWorkout.hasTrajectories
            if numbersForWorkout.paceCount > 0 {
                workout["pace"] = (try? pace(using: channel, number: numbersForWorkout.number, count: numbersForWorkout.paceCount)) ?? []
            }
            if numbersForWorkout.spO2Count > 0 {
                workout["spo2"] = (try? spo2(using: channel, number: numbersForWorkout.number, count: numbersForWorkout.spO2Count)) ?? []
            }
            if numbersForWorkout.sectionsCount > 0 {
                workout["sections"] = (try? sections(using: channel, number: numbersForWorkout.number, count: numbersForWorkout.sectionsCount)) ?? []
            }
            if options.includeWorkoutSamples && numbersForWorkout.dataCount > 0 {
                var samples: [[String: Any]] = []
                for dataNumber in 0..<numbersForWorkout.dataCount {
                    if let page = try? data(
                        using: channel,
                        number: numbersForWorkout.number,
                        dataNumber: dataNumber,
                        newSteps: newSteps
                    ) {
                        samples.append(page)
                    }
                }
                workout["data"] = samples
            }
            result.append(workout)
        }
        return result
    }

    /// `17/08` totals. Units follow `HuaweiWorkoutGbParser`: VO2max = maxMET * 3.5 / 65536.
    static func totals(using channel: HuaweiDataChannel, number: Int) throws -> [String: Any] {
        let response = try channel.request(
            serviceID: 0x17,
            commandID: 0x08,
            payload: HuaweiDataEncoding.container(0x81, [(0x02, HuaweiDataEncoding.bigEndian(UInt16(number), width: 2))])
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "17/08")
        guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first else {
            throw HuaweiDataError.malformed("17/08 response has no 0x81 container")
        }
        return parseTotals(container)
    }

    /// Decodes the `17/08` summary container (also used by the offline tests).
    static func parseTotals(_ container: HuaweiTLV) -> [String: Any] {
        func int(_ tag: UInt8) -> Int? { container.firstValue(for: tag).flatMap(HuaweiDataEncoding.int) }
        var result: [String: Any] = [:]
        if let value = int(0x02) { result["number"] = value }
        if let value = int(0x03) { result["status"] = value }
        if let value = int(0x04) { result["start"] = value; result["startISO"] = HuaweiDataEncoding.iso(value) }
        if let value = int(0x05) { result["end"] = value; result["endISO"] = HuaweiDataEncoding.iso(value) }
        if let value = int(0x06) { result["calories"] = value }
        if let value = int(0x07) { result["distanceMeters"] = value }
        if let value = int(0x08) { result["steps"] = value }
        if let value = int(0x09) { result["totalTime"] = value }
        if let value = int(0x12) { result["durationSeconds"] = value }
        if let value = int(0x0b) { result["elevationGainMeters"] = Double(value) / 10 }
        if let value = int(0x1b) { result["elevationLossMeters"] = Double(value) / 10 }
        if let value = int(0x1c) { result["maxAltitudeMeters"] = Double(value) / 10 }
        if let value = int(0x1d) { result["minAltitudeMeters"] = Double(value) / 10 }
        if let value = container.firstValue(for: 0x0c), value.count >= 2 {
            result["minHeartRate"] = Int(value[0])
            result["maxHeartRate"] = Int(value[1])
        }
        if let value = int(0x0d) { result["workoutLoad"] = value }
        if let value = int(0x0e) { result["trainingEffectAerobic"] = Double(value) / 10 }
        if let value = int(0x20) { result["trainingEffectAnaerobic"] = Double(value) / 10 }
        if let value = int(0x10) {
            result["maxMET"] = value
            result["vo2MaxMlKgMin"] = Double(value) * 3.5 / 65_536
        }
        if let value = int(0x11) { result["recoveryTimeMinutes"] = value }
        if let value = int(0x14) {
            result["type"] = value
            result["typeName"] = activityTypes[UInt8(value)] ?? "unknown(\(value))"
        }
        if let value = int(0x15) { result["swimType"] = value }
        if let value = int(0x16) { result["strokes"] = value }
        if let value = int(0x17) { result["avgStrokeRate"] = value }
        if let value = int(0x18) { result["poolLengthCm"] = value }
        if let value = int(0x19) { result["laps"] = value }
        if let value = int(0x1a) { result["avgSwolf"] = value }
        if let value = int(0x5b) { result["jumpRopeLongestStreak"] = value }
        if let value = int(0x5c) { result["jumpRopeTripped"] = value }
        if let value = int(0x63) { result["trainingPoints"] = value }
        if let value = container.firstValue(for: 0x66) { result["recoveryHeartRates"] = value.map { Int($0) } }
        var extras: [String: String] = [:]
        for item in (try? HuaweiDataEncoding.nested(container, tag: 0xe7)) ?? [] {
            guard let key = item.firstValue(for: 0x68).flatMap(HuaweiDataEncoding.int),
                  let value = item.firstValue(for: 0x69).flatMap(HuaweiDataEncoding.string) else { continue }
            extras[String(key)] = value
        }
        if !extras.isEmpty { result["extra"] = extras }
        return result
    }

    /// `17/0A`: one page of sample series. The header documents interval and per-sample fields.
    static func data(using channel: HuaweiDataChannel, number: Int, dataNumber: Int, newSteps: Bool) throws -> [String: Any] {
        var fields: [(tag: UInt8, value: Data)] = [
            (0x02, HuaweiDataEncoding.bigEndian(UInt16(number), width: 2)),
            (0x03, HuaweiDataEncoding.bigEndian(UInt16(dataNumber), width: 2)),
        ]
        if newSteps { fields.append((0x06, Data([0x01]))) }
        fields.append((0x07, Data()))
        let response = try channel.request(
            serviceID: 0x17,
            commandID: 0x0a,
            payload: HuaweiDataEncoding.container(0x81, fields)
        )
        let tlv = try HuaweiTLV.parse(response.payload)
        try HuaweiDataEncoding.checkError(tlv, request: "17/0A")
        guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first else {
            throw HuaweiDataError.malformed("17/0A response has no 0x81 container")
        }
        guard let header = container.firstValue(for: 0x04), header.count == 14 else {
            throw HuaweiDataError.malformed("17/0A header is not 14 bytes")
        }
        let raw = container.firstValue(for: 0x05) ?? Data()
        let innerLength = container.firstValue(for: 0x08).flatMap(HuaweiDataEncoding.int) ?? 0
        let innerBitmap = container.firstValue(for: 0x09).flatMap(HuaweiDataEncoding.int) ?? 0
        let bytes = [UInt8](header)
        let base = HuaweiDataEncoding.int(Data(bytes[4..<8])) ?? 0
        let interval = Int(bytes[8])
        let dataCount = HuaweiDataEncoding.int(Data(bytes[9..<11])) ?? 0
        let bitmap = HuaweiDataEncoding.int(Data(bytes[12..<14])) ?? 0
        let samples = decodeWorkoutSamples(
            raw: raw, count: dataCount, interval: interval, base: base,
            bitmap: bitmap, innerBitmap: innerBitmap, innerLength: innerLength
        )
        return [
            "dataNumber": container.firstValue(for: 0x03).flatMap(HuaweiDataEncoding.int) ?? dataNumber,
            "baseTimestamp": base,
            "intervalSeconds": interval,
            "sampleCount": dataCount,
            "samples": samples,
        ]
    }

    static let outerWidths = [1, 2, 1, 2, 2, 4, -1, 2, 2, 2]
    static let innerWidths = [2, 2, 2, 1, 2, 1, 1, 1, 1, 2, 2, 1, 2, 2, 2, 2, 1, 1, 1, 2, 2, 1, 2]
    static let innerNames = [
        "cadence", "stepLength", "groundContactTime", "impact", "swingAngle",
        "foreFootLanding", "midFootLanding", "backFootLanding", "eversionAngle",
        "hangTime", "impactHangRate", "rideCadence", "ap", "vo", "gtb", "vr",
        "ceiling", "temp", "spo2", "cns",
    ]
    static let innerScales: [String: Double] = ["ap": 10, "vo": 10, "gtb": 100, "vr": 10]
    static let outerNames = [
        "heartRate", "speed", "stepRate", "swolf", "strokeRate",
        "altitude", "inner", "calories", "frequency", "cyclingPower",
    ]

    static func decodeWorkoutSamples(
        raw: Data, count: Int, interval: Int, base: Int,
        bitmap: Int, innerBitmap: Int, innerLength: Int
    ) -> [[String: Any]] {
        let bytes = [UInt8](raw)
        guard count > 0 else { return [] }
        var offset = 0
        var samples: [[String: Any]] = []
        for index in 0..<count {
            var sample: [String: Any] = ["t": base + interval * index]
            var corrupted = false
            for (bit, width) in outerWidths.enumerated() where bitmap & (1 << bit) != 0 {
                let size = bit == 6 ? innerLength : width
                if bit == 6 {
                    guard offset + size <= bytes.count else { corrupted = true; break }
                    if innerLength > 0 {
                        decodeInner(Array(bytes[offset..<(offset + size)]), bitmap: innerBitmap, into: &sample)
                    }
                    offset += size
                    continue
                }
                guard offset + size <= bytes.count else { corrupted = true; break }
                let value = unsigned(bytes, offset, size)
                offset += size
                switch bit {
                case 0: sample["heartRate"] = value
                case 1: sample["speedMetersPerSecond"] = Double(value) / 10
                case 2: sample["stepRate"] = value
                case 3: sample["swolf"] = value
                case 4: sample["strokeRate"] = value
                case 5: sample["altitudeMeters"] = Double(value) / 10
                case 7: sample["calories"] = value
                case 8: sample["frequency"] = value
                case 9: sample["cyclingPower"] = value
                default: break
                }
            }
            if corrupted { break }
            samples.append(sample)
        }
        return samples
    }

    static func decodeInner(_ bytes: [UInt8], bitmap: Int, into sample: inout [String: Any]) {
        var offset = 0
        for (bit, name) in innerNames.enumerated() where bitmap & (1 << bit) != 0 {
            let width = innerWidths[bit]
            guard offset + width <= bytes.count else { return }
            let value = unsigned(bytes, offset, width)
            offset += width
            if let scale = innerScales[name] {
                sample[name] = Double(value) / scale
            } else {
                sample[name] = value
            }
        }
    }

    private static func unsigned(_ bytes: [UInt8], _ offset: Int, _ width: Int) -> Int {
        var value = 0
        for byte in bytes[offset..<(offset + width)] { value = (value << 8) | Int(byte) }
        return value
    }

    static func pace(using channel: HuaweiDataChannel, number: Int, count: Int) throws -> [[String: Any]] {
        var blocks: [[String: Any]] = []
        for paceNumber in 0..<min(count, 500) {
            let response = try channel.request(
                serviceID: 0x17,
                commandID: 0x0c,
                payload: HuaweiDataEncoding.container(0x81, [
                    (0x02, HuaweiDataEncoding.bigEndian(UInt16(number), width: 2)),
                    (0x08, HuaweiDataEncoding.bigEndian(UInt16(paceNumber), width: 2)),
                ])
            )
            let tlv = try HuaweiTLV.parse(response.payload)
            try HuaweiDataEncoding.checkError(tlv, request: "17/0C")
            guard let container = try HuaweiDataEncoding.nested(tlv, tag: 0x81).first else { continue }
            for item in try HuaweiDataEncoding.nested(container, tag: 0x83) {
                var block: [String: Any] = [:]
                if let value = item.firstValue(for: 0x04) { block["distance"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x05) { block["unit"] = HuaweiDataEncoding.int(value) == 1 ? "mile" : "km" }
                if let value = item.firstValue(for: 0x06) { block["paceSeconds"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x07) { block["pointIndex"] = HuaweiDataEncoding.int(value) }
                if let value = item.firstValue(for: 0x09) { block["correction"] = HuaweiDataEncoding.int(value) }
                blocks.append(block)
            }
        }
        return blocks
    }

    static func spo2(using channel: HuaweiDataChannel, number: Int, count: Int) throws -> [[String: Any]] {
        var blocks: [[String: Any]] = []
        for index in 0..<min(count, 500) {
            let response = try channel.request(
                serviceID: 0x17,
                commandID: 0x14,
                payload: HuaweiTLV.encode([
                    (0x01, HuaweiDataEncoding.bigEndian(UInt16(number), width: 2)),
                    (0x02, HuaweiDataEncoding.bigEndian(UInt16(index), width: 2)),
                    (0x03, Data()),
                ])
            )
            let tlv = try HuaweiTLV.parse(response.payload)
            try HuaweiDataEncoding.checkError(tlv, request: "17/14")
            for container in try HuaweiDataEncoding.nested(tlv, tag: 0x83) {
                for item in try HuaweiDataEncoding.nested(container, tag: 0x84) {
                    var block: [String: Any] = [:]
                    if let value = item.firstValue(for: 0x05) { block["interval"] = HuaweiDataEncoding.int(value) }
                    if let value = item.firstValue(for: 0x06) { block["value"] = HuaweiDataEncoding.int(value) }
                    blocks.append(block)
                }
            }
        }
        return blocks
    }

    static func sections(using channel: HuaweiDataChannel, number: Int, count: Int) throws -> [[String: Any]] {
        var sections: [[String: Any]] = []
        for index in 0..<min(count, 500) {
            let response = try channel.request(
                serviceID: 0x17,
                commandID: 0x16,
                payload: HuaweiTLV.encode([
                    (0x01, HuaweiDataEncoding.bigEndian(UInt16(number), width: 2)),
                    (0x02, HuaweiDataEncoding.bigEndian(UInt16(index), width: 2)),
                    (0x03, Data()),
                ])
            )
            let tlv = try HuaweiTLV.parse(response.payload)
            // 0x0001E079 is "no more sections" per Gadgetbridge, not an error worth aborting on.
            if let error = tlv.firstValue(for: 0x7f).flatMap(HuaweiDataEncoding.int), error != 100_000 { continue }
            for container in try HuaweiDataEncoding.nested(tlv, tag: 0x83) {
                for item in try HuaweiDataEncoding.nested(container, tag: 0x84) {
                    var section: [String: Any] = [:]
                    let mapping: [UInt8: String] = [
                        0x05: "number", 0x06: "time", 0x07: "distance", 0x08: "pace",
                        0x09: "heartRate", 0x0a: "cadence", 0x0b: "stepLength",
                        0x0c: "totalRise", 0x0d: "totalDescend", 0x0e: "groundContactTime",
                        0x0f: "groundImpact", 0x10: "swingAngle", 0x11: "eversion",
                        0x22: "avgCadence", 0x23: "intervalType", 0x28: "diveMaxDepth",
                        0x29: "underwaterTime", 0x2a: "breakTime",
                    ]
                    for field in item.values {
                        if let name = mapping[field.tag], let value = HuaweiDataEncoding.int(field.value) {
                            section[name] = value
                        }
                    }
                    if !section.isEmpty { sections.append(section) }
                }
            }
        }
        return sections
    }
}

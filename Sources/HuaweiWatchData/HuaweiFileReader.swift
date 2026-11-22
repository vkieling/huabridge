import Foundation
import HuaweiWatchCore

/// File area: TruSleep dictionary sync, legacy TruSleep files, stress (RRI), ECG and workout
/// GPS/PDR tracks. These are the only reads that send the required `file complete` reply; the
/// downloaded bytes are stored verbatim under the sample directory when one is configured.
public enum HuaweiFileReader {
    public static func read(
        using channel: HuaweiDataChannel,
        capabilities: HuaweiCapabilities,
        options: HuaweiFetchOptions
    ) throws -> [String: Any] {
        var result: [String: Any] = [
            "since": HuaweiDataEncoding.iso(Int(options.since.timeIntervalSince1970)),
            "until": HuaweiDataEncoding.iso(Int(options.until.timeIntervalSince1970)),
        ]
        let settings = try? HuaweiDeviceReader.settingRelated(using: channel)
        if let settings { result["syncSettings"] = settings }
        let newTruSleep = settings?["truSleepNewSync"] as? Bool ?? true
        let newRRISync = settings?["rriNewSync"] as? Bool ?? true
        let truSleepSupported = capabilities.supports(0x16, in: 0x07)

        if truSleepSupported {
            if capabilities.hasExpandedCapability(HuaweiExpandedCapability.dictSleepSync) {
                let dictionary = readDictionarySleep(using: channel, capabilities: capabilities, options: options)
                result["sleep"] = dictionary
                // The dictionary file can contain only older records; recent nights then live in
                // the legacy sleep_state.bin, so try it when the dictionary was empty.
                if let error = dictionary["error"] as? String,
                   error.localizedCaseInsensitiveContains("empty file") || error.localizedCaseInsensitiveContains("0 of") {
                    result["sleepLegacy"] = readLegacyTruSleep(using: channel, options: options)
                }
            } else {
                result["sleep"] = readLegacyTruSleep(using: channel, options: options)
            }
        } else {
            result["sleep"] = ["skipped": "07/16 TruSleep is not advertised"]
        }

        if capabilities.supports(0x09, in: 0x20) {
            result["stress"] = readStress(using: channel, options: options, newSync: newRRISync)
        } else {
            result["stress"] = ["skipped": "20/09 auto stress is not advertised"]
        }

        if capabilities.hasExpandedCapability(HuaweiExpandedCapability.ecg) {
            result["ecg"] = readECG(using: channel, options: options)
        } else {
            result["ecg"] = ["skipped": "expanded capability 106 (ECG) is not set"]
        }

        do {
            result["workoutFiles"] = try readWorkoutFiles(using: channel, options: options)
        } catch {
            result["workoutFiles"] = ["error": error.localizedDescription]
        }
        return result
    }

    // MARK: - Sleep

    static func readDictionarySleep(using channel: HuaweiDataChannel, capabilities: HuaweiCapabilities, options: HuaweiFetchOptions) -> [String: Any] {
        do {
            let data = try HuaweiFileDownloader.download(
                using: channel, name: "sequence_data", type: .sequenceData,
                since: options.since, until: options.until, dictID: 700013
            )
            try options.storeRawFile(data, name: "sequence_data.bin")
            let parsed = try HuaweiFileParsers.parseSequence(data)
            var sleeps: [[String: Any]] = []
            let supportsBedTime = capabilities.hasExpandedCapability(HuaweiExpandedCapability.bedTime)
            for record in parsed.records {
                var entry: [String: Any] = [
                    "start": record.start, "startISO": HuaweiDataEncoding.iso(record.start),
                    "end": record.end, "endISO": HuaweiDataEncoding.iso(record.end),
                ]
                let summary = try HuaweiFileParsers.sleepSummary(record.summary)
                entry["summary"] = summary
                let fallAsleep = summary["fallAsleepTime"] as? Int ?? record.start
                let bedTime = summary["bedTime"] as? Int ?? 0
                let valid = summary["validData"] as? Int
                let stageStart = (supportsBedTime && valid != -1 && bedTime > 0) ? bedTime : (fallAsleep / 60) * 60
                let stages = HuaweiFileParsers.sleepStages(details: record.details, start: stageStart)
                if !stages.isEmpty { entry["stages"] = stages }
                sleeps.append(entry)
            }
            return [
                "source": "sequence_data (dictionary 700013)",
                "header": [
                    "dictID": parsed.header.dictID, "fileType": parsed.header.fileType,
                    "fileVersion": parsed.header.fileVersion, "dataSize": parsed.header.dataSize,
                ],
                "sleeps": sleeps,
            ]
        } catch {
            return ["error": error.localizedDescription]
        }
    }

    static func readLegacyTruSleep(using channel: HuaweiDataChannel, options: HuaweiFetchOptions) -> [String: Any] {
        do {
            let files = try HuaweiFileDownloader.downloadLegacy(
                using: channel, type: .sleepState,
                since: options.since, until: options.until, fileKind: 0x01
            )
            var periods: [[String: Any]] = []
            for file in files {
                try options.storeRawFile(file.data, name: file.name)
                guard file.name.contains("sleep_state") else { continue }
                let bytes = [UInt8](file.data)
                var offset = 0
                while bytes.count - offset >= 16 {
                    let start = HuaweiFileParsers.littleInt(bytes, offset, 4)
                    let end = HuaweiFileParsers.littleInt(bytes, offset + 4, 4)
                    offset += 16
                    guard end > start else { continue }
                    periods.append([
                        "start": start, "startISO": HuaweiDataEncoding.iso(start),
                        "end": end, "endISO": HuaweiDataEncoding.iso(end),
                    ])
                }
            }
            return ["source": "sleep_state.bin", "periods": periods, "files": files.map(\.name)]
        } catch {
            return ["error": error.localizedDescription]
        }
    }

    // MARK: - Stress

    static func readStress(using channel: HuaweiDataChannel, options: HuaweiFetchOptions, newSync: Bool) -> [String: Any] {
        do {
            if newSync {
                let data = try HuaweiFileDownloader.download(
                    using: channel, name: "rrisqi_data.bin", type: .rri,
                    since: options.since, until: options.until
                )
                try options.storeRawFile(data, name: "rrisqi_data.bin")
                return HuaweiFileParsers.parseStress(data)
            }
            let files = try HuaweiFileDownloader.downloadLegacy(
                using: channel, type: .rri,
                since: options.since, until: options.until, fileKind: 0x04
            )
            var entries: [[String: Any]] = []
            for file in files {
                try options.storeRawFile(file.data, name: file.name)
                if let parsed = HuaweiFileParsers.parseStress(file.data)["entries"] as? [[String: Any]] {
                    entries.append(contentsOf: parsed)
                }
            }
            return ["entries": entries]
        } catch {
            return ["error": error.localizedDescription]
        }
    }

    // MARK: - ECG

    static func readECG(using channel: HuaweiDataChannel, options: HuaweiFetchOptions) -> [String: Any] {
        do {
            let data = try HuaweiFileDownloader.download(
                using: channel, name: "ecg_analysis_data.bin", type: .ecg,
                since: options.since, until: options.until
            )
            try options.storeRawFile(data, name: "ecg_analysis_data.bin")
            return HuaweiFileParsers.parseECG(data, includeSamples: options.includeECGSamples)
        } catch {
            return ["error": error.localizedDescription]
        }
    }

    // MARK: - Workout GPS/PDR

    static func readWorkoutFiles(using channel: HuaweiDataChannel, options: HuaweiFetchOptions) throws -> [[String: Any]] {
        var result: [[String: Any]] = []
        let numbers = try HuaweiWorkoutReader.numberList(using: channel, since: options.since, until: options.until)
        for workout in numbers.prefix(options.maxRecords) where workout.hasTrajectories {
            var entry: [String: Any] = ["workoutNumber": workout.number]
            for (suffix, type, parser) in [
                ("gps", HuaweiFileType.gps, { (data: Data) in HuaweiFileParsers.parseGPS(data) }),
                ("pdr", HuaweiFileType.pdr, { (data: Data) in HuaweiFileParsers.parsePDR(data) }),
            ] as [(String, HuaweiFileType, (Data) -> [String: Any])] {
                let name = "\(workout.number)_\(suffix).bin"
                do {
                    let data = try HuaweiFileDownloader.download(
                        using: channel, name: name, type: type,
                        since: options.since, until: options.until
                    )
                    try options.storeRawFile(data, name: name)
                    entry[suffix] = parser(data)
                } catch {
                    entry["\(suffix)Error"] = error.localizedDescription
                }
            }
            result.append(entry)
        }
        return result
    }
}

public extension HuaweiFetchOptions {
    /// Writes a raw file into the sample directory. Never writes outside it.
    func storeRawFile(_ data: Data, name: String) throws {
        guard let rawDirectory else { return }
        let safeName = name.replacingOccurrences(of: "/", with: "_")
        try FileManager.default.createDirectory(at: rawDirectory, withIntermediateDirectories: true)
        try data.write(to: rawDirectory.appendingPathComponent(safeName), options: .atomic)
    }
}

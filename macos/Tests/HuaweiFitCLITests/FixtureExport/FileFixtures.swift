import Foundation
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

// Raw-file fixtures: sequence_data (TruSleep dictionary), stress (rrisqi), ECG, GPS and PDR.
// Expected values come from HuaweiFileParsers; file layouts follow docs/data/files.md,
// docs/data/sleep.md and docs/data/workouts.md.
// Sources: DataReaderTests.swift; HuaweiFileParsers.swift.

enum FileFixtures {
    static func documents() -> [FixtureSuite] {
        [sequenceData(), stress(), ecg(), gps(), pdr()]
    }

    private static func sequenceData() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift"
        var cases: [FixtureCase] = []

        let fallAsleep: Int = 700_013_686
        let sleepScore: Int = 700_013_245
        let summary = HuaweiTLV.encode([
            (0x81, HuaweiTLV.encode([
                (0x82, HuaweiTLV.encode([
                    (0x03, FixtureJSON.be(fallAsleep, width: 4)),
                    (0x04, Data([0x01])),
                    (0x05, FixtureJSON.be(1_700_000_000, width: 4)),
                ])),
                (0x82, HuaweiTLV.encode([
                    (0x03, FixtureJSON.be(sleepScore, width: 4)),
                    (0x04, Data([0x01])),
                    (0x05, FixtureJSON.be(88, width: 4)),
                ])),
            ])),
        ])
        var details = FixtureJSON.le(3_600, width: 4) + Data([0x06, 0x00, 0x00, 0x00])
        details.append(FixtureJSON.le(1_800, width: 4) + Data([0x07, 0x00, 0x00, 0x00]))
        let file = sequenceFile(summary: summary, details: details)
        let parsed = try! HuaweiFileParsers.parseSequence(file)
        let record = parsed.records[0]
        cases.append(FixtureCase(
            name: "full-file-summary-and-stages",
            source: "DataReaderTests.testSequenceFileParsesSleepSummaryAndStages",
            input: ["fileHex": FixtureJSON.hex(file)],
            expected: [
                "header": [
                    "dataSize": parsed.header.dataSize,
                    "dictID": parsed.header.dictID,
                    "fileType": parsed.header.fileType,
                    "fileVersion": parsed.header.fileVersion,
                    "extraHex": FixtureJSON.hex(parsed.header.extra),
                ],
                "records": [
                    [
                        "start": record.start,
                        "end": record.end,
                        "dataVersion": record.dataVersion,
                        "summaryType": record.summaryType,
                        "summaryHex": FixtureJSON.hex(record.summary),
                        "detailsHex": FixtureJSON.hex(record.details),
                    ],
                ],
                "sleepSummary": try! HuaweiFileParsers.sleepSummary(record.summary),
                "sleepStages": HuaweiFileParsers.sleepStages(details: record.details, start: record.start),
            ]
        ))

        let unknownSummary = HuaweiTLV.encode([
            (0x81, HuaweiTLV.encode([
                (0x82, HuaweiTLV.encode([
                    (0x03, FixtureJSON.be(700_013_999, width: 4)),
                    (0x04, Data([0x01])),
                    (0x05, FixtureJSON.be(7, width: 4)),
                ])),
            ])),
        ])
        cases.append(FixtureCase(
            name: "summary-unknown-dictionary-id",
            source: "HuaweiFileParsers.sleepSummary unknown ids",
            input: ["summaryHex": FixtureJSON.hex(unknownSummary)],
            expected: ["output": try! HuaweiFileParsers.sleepSummary(unknownSummary)]
        ))

        let doubleSummary = HuaweiTLV.encode([
            (0x81, HuaweiTLV.encode([
                (0x82, HuaweiTLV.encode([
                    (0x03, FixtureJSON.be(700_013_824, width: 4)),
                    (0x04, Data([0x06])),
                    (0x05, FixtureJSON.be(Int(1.5.bitPattern), width: 8)),
                ])),
            ])),
        ])
        cases.append(FixtureCase(
            name: "summary-double-value",
            source: "HuaweiFileParsers.sequenceValue type 6",
            input: ["summaryHex": FixtureJSON.hex(doubleSummary)],
            expected: ["output": try! HuaweiFileParsers.sleepSummary(doubleSummary)]
        ))

        let mergedDetails = FixtureJSON.le(3_600, width: 4) + Data([0x06, 0x00, 0x00, 0x00])
            + FixtureJSON.le(7_200, width: 4) + Data([0x06, 0x00, 0x00, 0x00])
            + FixtureJSON.le(1_800, width: 4) + Data([0x07, 0x00, 0x00, 0x00])
            + FixtureJSON.le(60, width: 4) + Data([0x06, 0x00, 0x00, 0x00])
        cases.append(FixtureCase(
            name: "stages-merge-consecutive-same-status",
            source: "HuaweiFileParsers.sleepStages merge rule; docs/data/sleep.md",
            input: ["detailsHex": FixtureJSON.hex(mergedDetails), "start": 1_700_000_000],
            expected: ["stages": HuaweiFileParsers.sleepStages(details: mergedDetails, start: 1_700_000_000)]
        ))

        let short = Data(repeating: 0, count: 10)
        let shortAttempt = fixtureAttempt { try HuaweiFileParsers.parseSequence(short) }
        cases.append(FixtureCase(
            name: "rejects-file-shorter-than-header",
            source: "HuaweiFileParsers.parseSequence header guard",
            input: ["fileHex": FixtureJSON.hex(short)],
            expected: shortAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["records": []]
        ))

        var truncated = sequenceFile(summary: summary, details: details)
        truncated.removeLast(4)
        let truncatedParsed = try! HuaweiFileParsers.parseSequence(truncated)
        cases.append(FixtureCase(
            name: "truncated-detail-block-stops-at-last-complete-record",
            source: "HuaweiFileParsers.parseSequence truncation guard",
            input: ["fileHex": FixtureJSON.hex(truncated)],
            expected: ["recordCount": truncatedParsed.records.count]
        ))
        return FixtureSuite(group: "files", name: "sequence-data", generatedBy: generatedBy, cases: cases)
    }

    private static func sequenceFile(summary: Data, details: Data) -> Data {
        var file = Data()
        file.append(FixtureJSON.be(32 + 32 + summary.count + details.count, width: 4))
        file.append(FixtureJSON.be(700_013, width: 4))
        file.append(FixtureJSON.be(1, width: 2))
        file.append(FixtureJSON.be(1, width: 2))
        file.append(Data(repeating: 0, count: 20))
        file.append(FixtureJSON.be(1_700_000_000, width: 4))
        file.append(FixtureJSON.be(1_700_003_600, width: 4))
        file.append(Data([0x01, 0x02]))
        file.append(FixtureJSON.be(summary.count, width: 2))
        file.append(FixtureJSON.be(details.count, width: 4))
        file.append(Data(repeating: 0, count: 16))
        file.append(summary)
        file.append(details)
        return file
    }

    private static func stress() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift"
        var cases: [FixtureCase] = []

        var file = Data(repeating: 0, count: 48)
        file[12] = 0x00
        file[13] = 0x03
        file.append(FixtureJSON.be(1_700_000_000, width: 4))
        file.append(FixtureJSON.be(1_700_000_060, width: 4))
        file.append(FixtureJSON.be(7, width: 4))
        file.append(contentsOf: [55, 2, 0, 0, 1, 1])
        for _ in 0..<12 { file.append(Data(repeating: 0, count: 4)) }
        cases.append(FixtureCase(
            name: "version-3-entry",
            source: "DataReaderTests.testStressParserReadsVersion3Entries",
            input: ["fileHex": FixtureJSON.hex(file)],
            expected: ["output": HuaweiFileParsers.parseStress(file)]
        ))

        var multiple = Data(repeating: 0, count: 48)
        multiple[13] = 0x03
        for index in 0..<2 {
            multiple.append(FixtureJSON.be(1_700_000_000 + index * 60, width: 4))
            multiple.append(FixtureJSON.be(1_700_000_060 + index * 60, width: 4))
            multiple.append(FixtureJSON.be(7, width: 4))
            multiple.append(contentsOf: [UInt8(55 + index), 2, 0, 0, 1, 1])
            for _ in 0..<12 { multiple.append(FixtureJSON.leFloat(Float(index) - 0.5)) }
        }
        cases.append(FixtureCase(
            name: "version-3-multiple-entries-with-negative-features",
            source: "HuaweiFileParsers.parseStress entries",
            input: ["fileHex": FixtureJSON.hex(multiple)],
            expected: ["output": HuaweiFileParsers.parseStress(multiple)]
        ))

        var versionTwo = Data(repeating: 0, count: 48)
        versionTwo[13] = 0x02
        cases.append(FixtureCase(
            name: "version-2-is-not-parsed",
            source: "HuaweiFileParsers.parseStress version guard",
            input: ["fileHex": FixtureJSON.hex(versionTwo)],
            expected: ["output": HuaweiFileParsers.parseStress(versionTwo)]
        ))

        let short = Data(repeating: 0, count: 20)
        cases.append(FixtureCase(
            name: "short-file",
            source: "HuaweiFileParsers.parseStress header guard",
            input: ["fileHex": FixtureJSON.hex(short)],
            expected: ["output": HuaweiFileParsers.parseStress(short)]
        ))
        return FixtureSuite(group: "files", name: "stress", generatedBy: generatedBy, cases: cases)
    }

    private static func ecg() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift"
        var cases: [FixtureCase] = []

        func ecgFile(packageName: String, samples: [Float], version: UInt16 = 0) -> Data {
            var file = Data(repeating: 0, count: 6)
            file.append(FixtureJSON.be(Int(version), width: 2))
            file.append(UInt8(packageName.utf8.count))
            file.append(Data(repeating: 0, count: 23))
            file.append(Data(packageName.utf8))
            file.append(FixtureJSON.be(1_700_000_000, width: 4))
            file.append(FixtureJSON.be(1_700_000_060, width: 4))
            file.append(FixtureJSON.be(samples.count * 4, width: 4))
            file.append(Data("ECGSynthetic1.0".utf8))
            file.append(Data(repeating: 0, count: 32 - "ECGSynthetic1.0".utf8.count))
            file.append(FixtureJSON.be(2, width: 4))
            file.append(FixtureJSON.be(72, width: 2))
            file.append(Data([0x00, 0x00]))
            file.append(FixtureJSON.be(1, width: 4))
            for sample in samples { file.append(FixtureJSON.leFloat(sample)) }
            return file
        }

        let samples: [Float] = [0.25, -0.5, 1.0, 0]
        let file = ecgFile(packageName: "com.huawei.ecg", samples: samples)
        cases.append(FixtureCase(
            name: "version-0-with-samples",
            source: "HuaweiFileParsers.parseECG; docs/data/files.md",
            input: ["fileHex": FixtureJSON.hex(file), "includeSamples": true],
            expected: ["output": HuaweiFileParsers.parseECG(file, includeSamples: true)]
        ))
        cases.append(FixtureCase(
            name: "version-0-without-samples",
            source: "HuaweiFileParsers.parseECG; docs/data/files.md",
            input: ["fileHex": FixtureJSON.hex(file), "includeSamples": false],
            expected: ["output": HuaweiFileParsers.parseECG(file, includeSamples: false)]
        ))

        let unsupported = ecgFile(packageName: "com.huawei.ecg", samples: samples, version: 1)
        cases.append(FixtureCase(
            name: "unsupported-version",
            source: "HuaweiFileParsers.parseECG version guard",
            input: ["fileHex": FixtureJSON.hex(unsupported), "includeSamples": true],
            expected: ["output": HuaweiFileParsers.parseECG(unsupported, includeSamples: true)]
        ))

        let short = Data(repeating: 0, count: 12)
        cases.append(FixtureCase(
            name: "short-file",
            source: "HuaweiFileParsers.parseECG header guard",
            input: ["fileHex": FixtureJSON.hex(short), "includeSamples": true],
            expected: ["output": HuaweiFileParsers.parseECG(short, includeSamples: true)]
        ))
        return FixtureSuite(group: "files", name: "ecg", generatedBy: generatedBy, cases: cases)
    }

    private static func gps() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift"
        var cases: [FixtureCase] = []

        var file = Data(repeating: 0, count: 0x20)
        file.append(0x00)
        file.append(FixtureJSON.le(1_000, width: 4))
        file.append(FixtureJSON.leDouble(13.0))
        file.append(FixtureJSON.leDouble(52.0))
        while file.count < 62 { file.append(0) }
        file.append(Data([0x01, 0x00]))
        file.append(Data(repeating: 0, count: 2))
        file.append(FixtureJSON.leFloat(0))
        file.append(FixtureJSON.leFloat(0))
        file.append(Data(repeating: 0, count: 3))
        cases.append(FixtureCase(
            name: "no-altitude-first-point",
            source: "DataReaderTests.testGPSParserFollowsGadgetbridgeDeltas",
            input: ["fileHex": FixtureJSON.hex(file)],
            expected: ["output": HuaweiFileParsers.parseGPS(file)]
        ))

        var altitudeFile = Data(repeating: 0, count: 0x20)
        altitudeFile.append(0x03)
        altitudeFile.append(FixtureJSON.le(2_000, width: 4))
        altitudeFile.append(FixtureJSON.leDouble(13.0))
        altitudeFile.append(FixtureJSON.leDouble(52.0))
        altitudeFile.append(FixtureJSON.leDouble(100.0))
        while altitudeFile.count < 70 { altitudeFile.append(0) }
        altitudeFile.append(Data([0x02, 0x00]))
        altitudeFile.append(Data(repeating: 0, count: 2))
        altitudeFile.append(FixtureJSON.leFloat(0))
        altitudeFile.append(FixtureJSON.leFloat(0))
        altitudeFile.append(Data([0x00, 0x00, 0x01]))
        altitudeFile.append(FixtureJSON.le(105, width: 2))
        altitudeFile.append(Data(repeating: 0, count: 2))
        cases.append(FixtureCase(
            name: "altitude-supported-paused-point",
            source: "HuaweiFileParsers.parseGPS altitude branch; docs/data/files.md",
            input: ["fileHex": FixtureJSON.hex(altitudeFile)],
            expected: ["output": HuaweiFileParsers.parseGPS(altitudeFile)]
        ))

        let short = Data(repeating: 0, count: 10)
        cases.append(FixtureCase(
            name: "short-file",
            source: "HuaweiFileParsers.parseGPS header guard",
            input: ["fileHex": FixtureJSON.hex(short)],
            expected: ["output": HuaweiFileParsers.parseGPS(short)]
        ))
        return FixtureSuite(group: "files", name: "gps", generatedBy: generatedBy, cases: cases)
    }

    private static func pdr() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift"
        var cases: [FixtureCase] = []

        var file = Data(repeating: 0, count: 0x20)
        file.append(FixtureJSON.le(1_700_000_000, width: 4))
        file.append(Data([0x00, 0x00]))
        file.append(FixtureJSON.le(1, width: 2))
        file.append(FixtureJSON.le(9_000, width: 2))
        file.append(Data([10, 3]))
        file.append(FixtureJSON.le(2, width: 2))
        file.append(FixtureJSON.le(4_500, width: 2))
        file.append(Data([5, 1]))
        cases.append(FixtureCase(
            name: "two-points",
            source: "HuaweiFileParsers.parsePDR; docs/data/files.md",
            input: ["fileHex": FixtureJSON.hex(file)],
            expected: ["output": HuaweiFileParsers.parsePDR(file)]
        ))

        let short = Data(repeating: 0, count: 10)
        cases.append(FixtureCase(
            name: "short-file",
            source: "HuaweiFileParsers.parsePDR header guard",
            input: ["fileHex": FixtureJSON.hex(short)],
            expected: ["output": HuaweiFileParsers.parsePDR(short)]
        ))
        return FixtureSuite(group: "files", name: "pdr", generatedBy: generatedBy, cases: cases)
    }
}

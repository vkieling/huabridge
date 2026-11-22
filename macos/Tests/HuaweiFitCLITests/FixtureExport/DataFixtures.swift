import Foundation
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

// Data-area fixtures: activity, sleep, workouts, alarms, watchfaces, apps, music, contacts,
// P2P dictionary and file transfer. Expected values come from the production readers via a
// synthetic in-memory channel.
// Sources: DataReaderTests.swift; HuaweiActivityReader.swift, HuaweiWorkoutReader.swift,
// HuaweiAlarmReader.swift, HuaweiWatchfaceReader.swift, HuaweiSimpleReaders.swift,
// HuaweiP2PReader.swift, HuaweiFileDownloader.swift; docs/data/*.md.

enum DataFixtures {
    static func documents() -> [FixtureSuite] {
        [activity(), sleep(), workouts(), alarms(), watchfaces(), apps(), music(), contacts(), p2p(), fileTransfer()]
    }

    private static func activity() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        func sampleCase(_ name: String, data: Data, source: String) -> FixtureCase {
            var sample: [String: Any] = ["t": 1]
            HuaweiActivityReader.decodeStepSample(data, into: &sample)
            return FixtureCase(
                name: name,
                source: source,
                input: ["dataHex": FixtureJSON.hex(data)],
                expected: ["sample": sample]
            )
        }

        var first = Data([0x02 | 0x04 | 0x40])
        first.append(contentsOf: [0x00, 0x64])
        first.append(contentsOf: [0x13, 0x88])
        first.append(0x5a)
        cases.append(sampleCase(
            "step-sample-bitmap1-steps-calories-heart-rate",
            data: first,
            source: "DataReaderTests.testStepSampleBitmapDecodesOnlyPresentFields"
        ))

        var second = Data([0x80, 0x03])
        second.append(contentsOf: [0x61, 0x42])
        cases.append(sampleCase(
            "step-sample-second-bitmap-spo2-resting-heart-rate",
            data: second,
            source: "DataReaderTests.testStepSampleSecondBitmapCarriesSpo2AndRestingHeartRate"
        ))

        cases.append(sampleCase(
            "step-sample-truncated-emits-only-complete-fields",
            data: Data([0x02 | 0x04, 0x00]),
            source: "HuaweiActivityReader.decodeStepSample truncation guard"
        ))

        let totalsPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x83, HuaweiTLV.encode([
                (0x05, FixtureJSON.be(1200, width: 4)),
                (0x06, FixtureJSON.be(30, width: 2)),
                (0x07, FixtureJSON.be(900, width: 4)),
            ])),
            (0x83, HuaweiTLV.encode([
                (0x05, FixtureJSON.be(300, width: 4)),
                (0x06, FixtureJSON.be(12, width: 2)),
                (0x07, FixtureJSON.be(100, width: 4)),
            ])),
        ]))])
        let totalsChannel = try! makeFixtureChannel(responder: responder(["7/3": totalsPayload]))
        let totals = try! HuaweiActivityReader.totals(using: totalsChannel.channel)
        cases.append(FixtureCase(
            name: "totals-sums-nested-containers",
            source: "HuaweiActivityReader.totals; docs/data/activity.md",
            input: ["responses": ["7/3": FixtureJSON.hex(totalsPayload)]],
            expected: ["output": totals]
        ))

        var recordData = Data([0x02 | 0x04 | 0x40])
        recordData.append(contentsOf: [0x00, 0x64])
        recordData.append(contentsOf: [0x13, 0x88])
        recordData.append(0x5a)
        let recordsPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x02, FixtureJSON.be(0, width: 2)),
            (0x03, FixtureJSON.be(1_700_000_000, width: 4)),
            (0x84, HuaweiTLV.encode([
                (0x05, Data([0x00])),
                (0x06, recordData),
            ])),
            (0x84, HuaweiTLV.encode([
                (0x05, Data([0x01])),
                (0x06, Data([0x80, 0x02, 0x00, 0xc8])),
            ])),
        ]))])
        let recordsChannel = try! makeFixtureChannel(responder: responder(["7/11": recordsPayload]))
        let records = try! HuaweiActivityReader.stepRecords(
            using: recordsChannel.channel, count: 1, maxRecords: 10
        )
        cases.append(FixtureCase(
            name: "step-records-decode-per-minute-samples",
            source: "HuaweiActivityReader.stepRecords; docs/data/activity.md",
            input: ["responses": ["7/11": FixtureJSON.hex(recordsPayload)]],
            expected: ["output": records]
        ))

        let countPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x02, FixtureJSON.be(42, width: 2)),
        ]))])
        let countChannel = try! makeFixtureChannel(responder: responder(["7/10": countPayload]))
        let count = try! HuaweiActivityReader.stepRecordCount(
            using: countChannel.channel,
            since: Date(timeIntervalSince1970: 1_700_000_000),
            until: Date(timeIntervalSince1970: 1_700_003_600)
        )
        cases.append(FixtureCase(
            name: "step-record-count",
            source: "HuaweiActivityReader.stepRecordCount; docs/data/activity.md",
            input: ["responses": ["7/10": FixtureJSON.hex(countPayload)],
                    "since": 1_700_000_000, "until": 1_700_003_600],
            expected: ["count": count]
        ))
        return FixtureSuite(group: "data", name: "activity", generatedBy: generatedBy, cases: cases)
    }

    private static func sleep() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let start: UInt32 = 1_700_000_000
        var raw = FixtureJSON.be(Int(start), width: 4)
        raw.append(contentsOf: [0x00, 0x5a])
        let container = try! HuaweiTLV.parse(HuaweiTLV.encode([
            (0x02, Data([0x00, 0x01])),
            (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, raw)])),
        ]))
        let periods = HuaweiActivityReader.parseSleepContainer(container)
        cases.append(FixtureCase(
            name: "container-light-period",
            source: "DataReaderTests.testSleepContainerDecodesPeriods",
            input: ["payloadHex": FixtureJSON.hex(HuaweiTLV.encode([
                (0x02, Data([0x00, 0x01])),
                (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, raw)])),
            ]))],
            expected: ["periods": periods]
        ))

        let multi = try! HuaweiTLV.parse(HuaweiTLV.encode([
            (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, raw)])),
            (0x83, HuaweiTLV.encode([
                (0x04, Data([0x07])),
                (0x05, FixtureJSON.be(1_700_005_400, width: 4) + Data([0x00, 0x1e])),
            ])),
            (0x83, HuaweiTLV.encode([
                (0x04, Data([0x01])),
                (0x05, FixtureJSON.be(1_700_007_200, width: 4) + Data([0x00, 0x0a])),
            ])),
            (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, Data([0x01, 0x02]))])),
        ]))
        cases.append(FixtureCase(
            name: "container-multiple-and-unknown-types",
            source: "HuaweiActivityReader.parseSleepContainer; docs/data/sleep.md",
            input: ["payloadHex": FixtureJSON.hex(HuaweiTLV.encode([
                (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, raw)])),
                (0x83, HuaweiTLV.encode([
                    (0x04, Data([0x07])),
                    (0x05, FixtureJSON.be(1_700_005_400, width: 4) + Data([0x00, 0x1e])),
                ])),
                (0x83, HuaweiTLV.encode([
                    (0x04, Data([0x01])),
                    (0x05, FixtureJSON.be(1_700_007_200, width: 4) + Data([0x00, 0x0a])),
                ])),
                (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, Data([0x01, 0x02]))])),
            ]))],
            expected: ["periods": HuaweiActivityReader.parseSleepContainer(multi)]
        ))

        let countPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x02, FixtureJSON.be(1, width: 2)),
        ]))])
        let recordPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x02, FixtureJSON.be(0, width: 2)),
            (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, raw)])),
        ]))])
        let channel = try! makeFixtureChannel(responder: responder(["7/12": countPayload, "7/13": recordPayload]))
        let output = try! HuaweiActivityReader.readSleep(
            using: channel.channel,
            options: HuaweiFetchOptions(
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600),
                maxRecords: 10
            )
        )
        cases.append(FixtureCase(
            name: "read-sleep-basic",
            source: "HuaweiActivityReader.readSleep; docs/data/sleep.md",
            input: ["responses": ["7/12": FixtureJSON.hex(countPayload), "7/13": FixtureJSON.hex(recordPayload)],
                    "since": 1_700_000_000, "until": 1_700_003_600, "maxRecords": 10],
            expected: ["output": output]
        ))
        return FixtureSuite(group: "data", name: "sleep", generatedBy: generatedBy, cases: cases)
    }

    private static func workouts() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let totalsFields: [(UInt8, Data)] = [
            (0x02, Data([0x00, 0x07])),
            (0x04, Data([0x65, 0x00, 0x00, 0x00])),
            (0x05, Data([0x65, 0x00, 0x0e, 0x10])),
            (0x06, Data([0x00, 0x00, 0x01, 0x2c])),
            (0x0c, Data([0x5f, 0xb4])),
            (0x0e, Data([0x00, 0x00, 0x00, 0x23])),
            (0x10, Data([0x00, 0x01, 0x00, 0x00])),
            (0x14, Data([0x01])),
        ]
        let totalsContainer = try! HuaweiTLV.parse(HuaweiTLV.encode(totalsFields))
        cases.append(FixtureCase(
            name: "summary-computes-vo2max-from-max-met",
            source: "DataReaderTests.testWorkoutTotalsComputeVO2MaxFromMaxMET",
            input: ["containerPayloadHex": FixtureJSON.hex(HuaweiTLV.encode(totalsFields))],
            expected: ["output": HuaweiWorkoutReader.parseTotals(totalsContainer)]
        ))

        let typeContainer = try! HuaweiTLV.parse(HuaweiTLV.encode([
            (0x02, Data([0x00, 0x2a])),
            (0x06, Data([0x00, 0x00, 0x00, 0xc8])),
            (0x14, Data([0xbd])),
        ]))
        cases.append(FixtureCase(
            name: "summary-activity-type-table",
            source: "HuaweiWorkoutReader.parseTotals activity type table; docs/data/workouts.md",
            input: ["containerPayloadHex": FixtureJSON.hex(HuaweiTLV.encode([
                (0x02, Data([0x00, 0x2a])),
                (0x06, Data([0x00, 0x00, 0x00, 0xc8])),
                (0x14, Data([0xbd])),
            ]))],
            expected: ["output": HuaweiWorkoutReader.parseTotals(typeContainer)]
        ))

        let unknownType = try! HuaweiTLV.parse(HuaweiTLV.encode([(0x14, Data([0xc8]))]))
        cases.append(FixtureCase(
            name: "summary-unknown-activity-type",
            source: "HuaweiWorkoutReader.parseTotals unknown type",
            input: ["containerPayloadHex": FixtureJSON.hex(HuaweiTLV.encode([(0x14, Data([0xc8]))]))],
            expected: ["output": HuaweiWorkoutReader.parseTotals(unknownType)]
        ))

        var sampleBytes = Data()
        sampleBytes.append(contentsOf: [120, 0x00, 0x1c, 0x00, 0x00, 0x01, 0xf4])
        sampleBytes.append(contentsOf: [121, 0x00, 0x1e, 0x00, 0x00, 0x01, 0xfe])
        let samples = HuaweiWorkoutReader.decodeWorkoutSamples(
            raw: sampleBytes, count: 2, interval: 1, base: 1000,
            bitmap: 0x23, innerBitmap: 0, innerLength: 0
        )
        cases.append(FixtureCase(
            name: "samples-heart-rate-speed-altitude",
            source: "HuaweiWorkoutReader.decodeWorkoutSamples; docs/data/workouts.md",
            input: ["rawHex": FixtureJSON.hex(sampleBytes), "count": 2, "interval": 1, "base": 1000,
                    "bitmap": 0x23, "innerBitmap": 0, "innerLength": 0],
            expected: ["samples": samples]
        ))

        var innerSample = Data([0x7a])
        innerSample.append(contentsOf: [0x00, 0xb4, 0x00, 0xc8, 0x01, 0x2c, 0x00, 0x64])
        let inner = HuaweiWorkoutReader.decodeWorkoutSamples(
            raw: innerSample, count: 1, interval: 2, base: 2000,
            bitmap: 0x40 | 0x01, innerBitmap: (1 << 0) | (1 << 1) | (1 << 12) | (1 << 14),
            innerLength: 8
        )
        cases.append(FixtureCase(
            name: "samples-inner-block",
            source: "HuaweiWorkoutReader.decodeWorkoutSamples inner block; docs/data/workouts.md",
            input: ["rawHex": FixtureJSON.hex(innerSample), "count": 1, "interval": 2, "base": 2000,
                    "bitmap": 0x41, "innerBitmap": (1 << 0) | (1 << 1) | (1 << 12) | (1 << 14),
                    "innerLength": 8],
            expected: ["samples": inner]
        ))

        let summaryPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode(totalsFields))])
        let summaryChannel = try! makeFixtureChannel(responder: responder(["23/8": summaryPayload]))
        let summary = try! HuaweiWorkoutReader.totals(using: summaryChannel.channel, number: 7)
        cases.append(FixtureCase(
            name: "summary-via-17-08",
            source: "HuaweiWorkoutReader.totals; docs/data/workouts.md",
            input: ["responses": ["23/8": FixtureJSON.hex(summaryPayload)]],
            expected: ["output": summary]
        ))
        return FixtureSuite(group: "data", name: "workouts", generatedBy: generatedBy, cases: cases)
    }

    private static func alarms() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let eventsPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x82, HuaweiTLV.encode([
                (0x03, Data([0x00])),
                (0x04, Data([0x01])),
                (0x05, FixtureJSON.be(0x07_1e, width: 2)),
                (0x06, Data([0x1f])),
                (0x07, Data("Wake".utf8)),
            ])),
            (0x82, HuaweiTLV.encode([
                (0x03, Data([0x01])),
                (0x04, Data([0x00])),
                (0x05, FixtureJSON.be(0x16_2d, width: 2)),
                (0x06, Data([0x00])),
            ])),
        ]))])
        let channel = try! makeFixtureChannel(responder: responder(["8/3": eventsPayload]))
        let events = try! HuaweiAlarmReader.eventAlarms(using: channel.channel)
        cases.append(FixtureCase(
            name: "event-alarms",
            source: "HuaweiAlarmReader.eventAlarms; docs/data/other.md",
            input: ["responses": ["8/3": FixtureJSON.hex(eventsPayload)]],
            expected: ["output": events]
        ))

        let smartPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x82, HuaweiTLV.encode([
                (0x04, Data([0x01])),
                (0x05, FixtureJSON.be(0x07_00, width: 2)),
                (0x06, Data([0x7f])),
                (0x07, Data([0x1e])),
            ])),
        ]))])
        let smartChannel = try! makeFixtureChannel(responder: responder(["8/4": smartPayload]))
        let smart = try! HuaweiAlarmReader.smartAlarm(using: smartChannel.channel)
        cases.append(FixtureCase(
            name: "smart-alarm",
            source: "HuaweiAlarmReader.smartAlarm; docs/data/other.md",
            input: ["responses": ["8/4": FixtureJSON.hex(smartPayload)]],
            expected: ["output": smart ?? [:]]
        ))

        let capabilities = HuaweiCapabilities(
            supportedServices: [0x08],
            supportedCommandsByService: [0x08: [0x03, 0x04]],
            expandedCapabilityIDs: []
        )
        let readChannel = try! makeFixtureChannel(responder: responder([
            "8/3": eventsPayload, "8/4": smartPayload,
        ]))
        cases.append(FixtureCase(
            name: "read-event-and-smart-alarms",
            source: "HuaweiAlarmReader.read; docs/data/other.md",
            input: ["responses": ["8/3": FixtureJSON.hex(eventsPayload), "8/4": FixtureJSON.hex(smartPayload)],
                    "capabilities": [0x08]],
            expected: ["output": try! HuaweiAlarmReader.read(using: readChannel.channel, capabilities: capabilities)]
        ))
        return FixtureSuite(group: "data", name: "alarms", generatedBy: generatedBy, cases: cases)
    }

    private static func watchfaces() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let parametersPayload = HuaweiTLV.encode([
            (0x01, Data("2.0".utf8)),
            (0x02, FixtureJSON.be(390, width: 2)),
            (0x03, FixtureJSON.be(450, width: 2)),
            (0x04, Data([0x01])),
            (0x05, Data([0x02])),
            (0x06, Data("1.0;1.1".utf8)),
        ])
        let parametersChannel = try! makeFixtureChannel(responder: responder(["39/1": parametersPayload]))
        let parameters = try! HuaweiWatchfaceReader.parameters(using: parametersChannel.channel)
        cases.append(FixtureCase(
            name: "parameters",
            source: "HuaweiWatchfaceReader.parameters; docs/data/other.md",
            input: ["responses": ["39/1": FixtureJSON.hex(parametersPayload)]],
            expected: ["output": parameters]
        ))

        let installedPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x82, HuaweiTLV.encode([
                (0x03, Data("face001.hwt".utf8)),
                (0x04, Data("1.0".utf8)),
                (0x05, Data([0x01 | 0x02 | 0x08 | 0x20])),
                (0x07, Data([0x00])),
            ])),
            (0x82, HuaweiTLV.encode([
                (0x03, Data("face002.hwt".utf8)),
                (0x04, Data("1.1".utf8)),
                (0x05, Data([0x80])),
            ])),
        ]))])
        let installedChannel = try! makeFixtureChannel(responder: responder(["39/2": installedPayload]))
        let installed = try! HuaweiWatchfaceReader.installed(using: installedChannel.channel)
        cases.append(FixtureCase(
            name: "installed-faces",
            source: "HuaweiWatchfaceReader.installed; docs/data/other.md",
            input: ["responses": ["39/2": FixtureJSON.hex(installedPayload)]],
            expected: ["output": installed]
        ))

        let namesPayload = HuaweiTLV.encode([(0x82, HuaweiTLV.encode([
            (0x83, HuaweiTLV.encode([
                (0x04, Data("face001.hwt".utf8)),
                (0x05, Data("Synthetic One".utf8)),
            ])),
            (0x83, HuaweiTLV.encode([
                (0x04, Data("face002.hwt".utf8)),
                (0x05, Data("Synthetic Two".utf8)),
            ])),
        ]))])
        let namesChannel = try! makeFixtureChannel(responder: responder(["39/6": namesPayload]))
        let names = try! HuaweiWatchfaceReader.names(using: namesChannel.channel, faces: installed)
        cases.append(FixtureCase(
            name: "display-names",
            source: "HuaweiWatchfaceReader.names; docs/data/other.md",
            input: ["responses": ["39/6": FixtureJSON.hex(namesPayload)],
                    "faces": installed],
            expected: ["output": names]
        ))

        let readChannel = try! makeFixtureChannel(responder: responder([
            "39/1": parametersPayload, "39/2": installedPayload, "39/6": namesPayload,
        ]))
        cases.append(FixtureCase(
            name: "read-parameters-faces-and-names",
            source: "HuaweiWatchfaceReader.read; docs/data/other.md",
            input: ["responses": ["39/1": FixtureJSON.hex(parametersPayload),
                                  "39/2": FixtureJSON.hex(installedPayload),
                                  "39/6": FixtureJSON.hex(namesPayload)]],
            expected: ["output": try! HuaweiWatchfaceReader.read(using: readChannel.channel)]
        ))
        return FixtureSuite(group: "data", name: "watchfaces", generatedBy: generatedBy, cases: cases)
    }

    private static func apps() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let parametersPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x82, HuaweiTLV.encode([
                (0x03, Data([0x01])),
                (0x04, Data([0x0a])),
                (0x05, Data("5.1".utf8)),
                (0x06, Data("round".utf8)),
                (0x07, FixtureJSON.be(390, width: 2)),
                (0x08, FixtureJSON.be(450, width: 2)),
                (0x09, Data([0x02])),
                (0x0a, Data("user".utf8)),
            ])),
        ]))])
        let parametersChannel = try! makeFixtureChannel(responder: responder(["42/6": parametersPayload]))
        let parameters = try! HuaweiAppReader.parameters(using: parametersChannel.channel)
        cases.append(FixtureCase(
            name: "parameters",
            source: "HuaweiAppReader.parameters; docs/data/other.md",
            input: ["responses": ["42/6": FixtureJSON.hex(parametersPayload)]],
            expected: ["output": parameters]
        ))

        let installedPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x82, HuaweiTLV.encode([
                (0x03, Data("com.example.one".utf8)),
                (0x04, Data("1.0.0".utf8)),
                (0x05, FixtureJSON.be(4096, width: 4)),
                (0x06, Data("One".utf8)),
                (0x07, FixtureJSON.be(1_700_000_000, width: 4)),
                (0x09, Data([0x01, 0x00])),
                (0x0d, Data([0x01])),
            ])),
            (0x82, HuaweiTLV.encode([
                (0x03, Data("com.example.two".utf8)),
                (0x04, Data("2.0.0".utf8)),
            ])),
        ]))])
        let installedChannel = try! makeFixtureChannel(responder: responder(["42/3": installedPayload]))
        let installed = try! HuaweiAppReader.installed(using: installedChannel.channel)
        cases.append(FixtureCase(
            name: "installed-apps",
            source: "HuaweiAppReader.installed; docs/data/other.md",
            input: ["responses": ["42/3": FixtureJSON.hex(installedPayload)]],
            expected: ["output": installed]
        ))

        let readChannel = try! makeFixtureChannel(responder: responder([
            "42/6": parametersPayload, "42/3": installedPayload,
        ]))
        cases.append(FixtureCase(
            name: "read-parameters-and-apps",
            source: "HuaweiAppReader.read; docs/data/other.md",
            input: ["responses": ["42/6": FixtureJSON.hex(parametersPayload),
                                  "42/3": FixtureJSON.hex(installedPayload)]],
            expected: ["output": try! HuaweiAppReader.read(using: readChannel.channel)]
        ))
        return FixtureSuite(group: "data", name: "apps", generatedBy: generatedBy, cases: cases)
    }

    private static func music() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let infoPayload = HuaweiTLV.encode([
            (0x01, Data([0x01])),
            (0x02, FixtureJSON.be(1_048_576, width: 4)),
            (0x03, Data([0x0f])),
            (0x04, FixtureJSON.be(100, width: 2)),
            (0x05, FixtureJSON.be(2, width: 2)),
        ])
        let listPayload = HuaweiTLV.encode([
            (0x04, FixtureJSON.be(1, width: 2)),
            (0x82, HuaweiTLV.encode([
                (0x83, HuaweiTLV.encode([
                    (0x04, Data([0x00])),
                    (0x05, Data("Synthetic Song".utf8)),
                    (0x06, Data("Synthetic Artist".utf8)),
                    (0x07, Data("song001.mp3".utf8)),
                ])),
            ])),
        ])
        let playlistsPayload = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x82, HuaweiTLV.encode([
                (0x03, Data([0x01])),
                (0x04, Data("Favourites".utf8)),
                (0x05, Data([0x02])),
            ])),
        ]))])
        let channel = try! makeFixtureChannel(responder: responder([
            "37/4": infoPayload, "37/5": listPayload, "37/6": playlistsPayload,
        ]))
        let output = try! HuaweiMusicReader.read(using: channel.channel)
        cases.append(FixtureCase(
            name: "read-capabilities-track-and-playlist",
            source: "HuaweiMusicReader.read; docs/data/other.md",
            input: ["responses": ["37/4": FixtureJSON.hex(infoPayload),
                                  "37/5": FixtureJSON.hex(listPayload),
                                  "37/6": FixtureJSON.hex(playlistsPayload)]],
            expected: ["output": output]
        ))
        return FixtureSuite(group: "data", name: "music", generatedBy: generatedBy, cases: cases)
    }

    private static func contacts() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let payload = HuaweiTLV.encode([(0x01, Data([0x00, 0x64]))])
        let channel = try! makeFixtureChannel(responder: responder(["3/2": payload]))
        let capabilities = HuaweiCapabilities(
            supportedServices: [0x03],
            supportedCommandsByService: [0x03: [0x02]],
            expandedCapabilityIDs: []
        )
        let output = try! HuaweiContactsReader.read(using: channel.channel, capabilities: capabilities)
        cases.append(FixtureCase(
            name: "max-contact-capacity",
            source: "HuaweiContactsReader.read; docs/data/other.md",
            input: ["responses": ["3/2": FixtureJSON.hex(payload)], "capabilities": [0x03]],
            expected: ["output": output]
        ))
        let unsupported = fixtureAttempt {
            try HuaweiContactsReader.read(
                using: channel.channel,
                capabilities: HuaweiCapabilities(supportedServices: [0x03],
                                                  supportedCommandsByService: [0x03: []],
                                                  expandedCapabilityIDs: [])
            )
        }
        cases.append(FixtureCase(
            name: "rejects-missing-command-capability",
            source: "HuaweiContactsReader.read capability gate",
            input: ["responses": ["3/2": FixtureJSON.hex(payload)], "capabilities": []],
            expected: unsupported.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["output": [:]]
        ))
        return FixtureSuite(group: "data", name: "contacts", generatedBy: generatedBy, cases: cases)
    }

    private static func p2p() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let framePayload = HuaweiTLV.encode([
            (0x01, Data([0x02])),
            (0x02, Data([0x00, 0x07])),
            (0x03, Data("hw.unitedevice.datadictionarysync".utf8)),
            (0x04, Data("hw.watch.health.filesync".utf8)),
            (0x05, Data("UniteDeviceManagement".utf8)),
            (0x06, Data("SystemApp".utf8)),
            (0x07, Data([0x01, 0x02])),
            (0x08, Data([0x00, 0x00, 0x00, 0xcf])),
        ])
        let packet = try! P2PPacket(framePayload)
        cases.append(FixtureCase(
            name: "packet-parse",
            source: "HuaweiP2PReader.P2PPacket; docs/data/p2p.md",
            input: ["payloadHex": FixtureJSON.hex(framePayload)],
            expected: ["packet": [
                "command": Int(packet.command),
                "sequence": Int(packet.sequence),
                "source": packet.source,
                "destination": packet.destination,
                "dataHex": FixtureJSON.hex(packet.data ?? Data()),
                "code": packet.code ?? 0,
            ]]
        ))

        let capabilities = HuaweiCapabilities(
            supportedServices: [0x34],
            supportedCommandsByService: [0x34: [0x01]],
            expandedCapabilityIDs: [29, 235]
        )
        let script = P2PScript()
        let channel = try! makeFixtureChannel(responder: script.respond)
        let output = try! HuaweiP2PReader.read(
            using: channel.channel,
            capabilities: capabilities,
            options: HuaweiFetchOptions(
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600),
                maxRecords: 10
            )
        )
        cases.append(FixtureCase(
            name: "read-temperature-and-hrv",
            source: "HuaweiP2PReader.read; docs/data/p2p.md",
            input: ["capabilities": [0x34], "expandedIds": [29, 235],
                    "since": 1_700_000_000, "until": 1_700_003_600,
                    "script": ["pingCode": 0xca, "page1": "one recorded value",
                               "page2": "command-3 with an empty data body"]],
            expected: ["output": output]
        ))

        let ackOnly = P2PScript(secondPage: .ackWithoutData)
        let ackOnlyChannel = try! makeFixtureChannel(responder: ackOnly.respond)
        let ackOnlyOutput = try! HuaweiP2PReader.read(
            using: ackOnlyChannel.channel,
            capabilities: capabilities,
            options: HuaweiFetchOptions(
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600),
                maxRecords: 10
            )
        )
        cases.append(FixtureCase(
            name: "page-two-ack-without-data",
            source: "HuaweiP2PReader.read empty-ack branch; docs/data/p2p.md",
            input: ["capabilities": [0x34], "expandedIds": [29, 235],
                    "since": 1_700_000_000, "until": 1_700_003_600,
                    "script": ["pingCode": 0xca, "page1": "one recorded value",
                               "page2": "command-3 acknowledgement without a data field"]],
            expected: ["output": ackOnlyOutput]
        ))

        let unavailable = try! makeFixtureChannel(responder: { message in
            guard message.commandID == 0x01 else { return [] }
            let reply = HuaweiTLV.encode([
                (0x01, Data([0x03])),
                (0x02, Data([0x00, 0x01])),
                (0x03, Data("hw.watch.health.filesync".utf8)),
                (0x04, Data("com.huawei.health".utf8)),
                (0x08, Data([0x00])),
            ])
            return [HuaweiMessage(serviceID: 0x34, commandID: 0x01, payload: reply, wireData: Data())]
        })
        let unavailableOutput = try! HuaweiP2PReader.read(
            using: unavailable.channel,
            capabilities: HuaweiCapabilities(supportedServices: [0x34],
                                              supportedCommandsByService: [0x34: [0x01]],
                                              expandedCapabilityIDs: [29]),
            options: HuaweiFetchOptions(
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600),
                maxRecords: 10
            )
        )
        cases.append(FixtureCase(
            name: "ping-without-ca-is-unavailable",
            source: "HuaweiP2PReader.read ping gate; docs/data/p2p.md",
            input: ["pingCode": 0x00],
            expected: ["output": unavailableOutput]
        ))
        return FixtureSuite(group: "data", name: "p2p", generatedBy: generatedBy, cases: cases)
    }

    private static func fileTransfer() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift"
        var cases: [FixtureCase] = []

        let initPayload = HuaweiTLV.encode([
            (0x01, Data("rrisqi_data.bin".utf8)),
            (0x02, Data([0x10])),
            (0x03, Data([0x10])),
            (0x04, Data([0x00, 0x00, 0x00, 0x06])),
        ])
        let infoPayload = HuaweiTLV.encode([
            (0x01, Data([0x10])),
            (0x02, Data([0x02])),
            (0x03, Data([0x00, 0x04])),
            (0x04, Data([0x00, 0x00, 0x00, 0x06])),
            (0x05, Data([0x01])),
        ])
        let blockScript = DownloadScript(initPayload: initPayload, infoPayload: infoPayload, fileId: 0x10)
        let channel = try! makeFixtureChannel(responder: blockScript.respond)
        let data = try! HuaweiFileDownloader.download(
            using: channel.channel,
            name: "rrisqi_data.bin",
            type: .rri,
            since: Date(timeIntervalSince1970: 1_700_000_000),
            until: Date(timeIntervalSince1970: 1_700_003_600)
        )
        let blockRequests = blockScript.blockRequests
        cases.append(FixtureCase(
            name: "new-sync-download-two-pushes",
            source: "DataReaderTests.testFileDownloaderSendsBlocksAndCollectsPushes",
            input: [
                "initPayloadHex": FixtureJSON.hex(initPayload),
                "infoPayloadHex": FixtureJSON.hex(infoPayload),
                "blocks": 2,
                "since": 1_700_000_000,
                "until": 1_700_003_600,
            ],
            expected: [
                "dataHex": FixtureJSON.hex(data),
                "blockRequests": blockRequests,
                "completed": blockScript.completed,
            ]
        ))

        let emptyInit = HuaweiTLV.encode([
            (0x01, Data("rrisqi_data.bin".utf8)),
            (0x02, Data([0x10])),
            (0x03, Data([0x10])),
            (0x04, Data([0x00, 0x00, 0x00, 0x00])),
        ])
        let emptyScript = DownloadScript(initPayload: emptyInit, infoPayload: infoPayload, fileId: 0x10)
        let emptyChannel = try! makeFixtureChannel(responder: emptyScript.respond)
        let emptyAttempt = fixtureAttempt {
            try HuaweiFileDownloader.download(
                using: emptyChannel.channel, name: "rrisqi_data.bin", type: .rri,
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600)
            )
        }
        cases.append(FixtureCase(
            name: "new-sync-rejects-empty-file",
            source: "HuaweiFileDownloader.download size guard",
            input: ["initPayloadHex": FixtureJSON.hex(emptyInit), "infoPayloadHex": FixtureJSON.hex(infoPayload)],
            expected: emptyAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["dataHex": ""]
        ))

        let mismatchScript = DownloadScript(
            initPayload: initPayload, infoPayload: infoPayload, fileId: 0x11
        )
        let mismatchChannel = try! makeFixtureChannel(responder: mismatchScript.respond)
        let mismatchAttempt = fixtureAttempt {
            try HuaweiFileDownloader.download(
                using: mismatchChannel.channel, name: "rrisqi_data.bin", type: .rri,
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600)
            )
        }
        cases.append(FixtureCase(
            name: "new-sync-rejects-wrong-file-id",
            source: "HuaweiFileDownloader.download file-id guard",
            input: ["initPayloadHex": FixtureJSON.hex(initPayload), "infoPayloadHex": FixtureJSON.hex(infoPayload),
                    "pushFileId": 0x11],
            expected: mismatchAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["dataHex": ""]
        ))

        let incompleteInfo = HuaweiTLV.encode([
            (0x01, Data([0x10])),
            (0x02, Data([0x02])),
            (0x03, Data([0x00, 0x04])),
            (0x04, Data([0x00, 0x00, 0x00, 0x06])),
            (0x05, Data([0x01])),
        ])
        let incompleteScript = DownloadScript(
            initPayload: initPayload, infoPayload: incompleteInfo, fileId: 0x10, pushes: 1
        )
        let incompleteChannel = try! makeFixtureChannel(responder: incompleteScript.respond)
        let incompleteAttempt = fixtureAttempt {
            try HuaweiFileDownloader.download(
                using: incompleteChannel.channel, name: "rrisqi_data.bin", type: .rri,
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600)
            )
        }
        cases.append(FixtureCase(
            name: "new-sync-rejects-incomplete-transfer",
            source: "HuaweiFileDownloader.download completeness guard",
            input: ["initPayloadHex": FixtureJSON.hex(initPayload), "infoPayloadHex": FixtureJSON.hex(incompleteInfo),
                    "pushes": 1],
            expected: incompleteAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["dataHex": ""]
        ))
        return FixtureSuite(group: "data", name: "file-transfer", generatedBy: generatedBy, cases: cases)
    }

    private static func responder(_ responses: [String: Data]) -> (HuaweiMessage) throws -> [HuaweiMessage] {
        { message in
            guard let payload = responses["\(message.serviceID)/\(message.commandID)"] else { return [] }
            return [HuaweiMessage(serviceID: message.serviceID, commandID: message.commandID,
                                  payload: payload, wireData: Data())]
        }
    }
}

/// Scripted 2C file download: init, info, then one push per block request.
private final class DownloadScript {
    private let initPayload: Data
    private let infoPayload: Data
    private let fileId: UInt8
    private let pushes: Int
    private var blockIndex = 0
    private var completion = false
    private(set) var blockRequests: [[[String: Any]]] = []

    init(initPayload: Data, infoPayload: Data, fileId: UInt8, pushes: Int = 2) {
        self.initPayload = initPayload
        self.infoPayload = infoPayload
        self.fileId = fileId
        self.pushes = pushes
    }

    var completed: Bool { completion }

    func respond(_ message: HuaweiMessage) throws -> [HuaweiMessage] {
        guard message.serviceID == 0x2c else { return [] }
        switch message.commandID {
        case 0x01:
            return [HuaweiMessage(serviceID: 0x2c, commandID: 0x01, payload: initPayload, wireData: Data())]
        case 0x03:
            return [HuaweiMessage(serviceID: 0x2c, commandID: 0x03, payload: infoPayload, wireData: Data())]
        case 0x04:
            let tlv = try HuaweiTLV.parse(message.payload)
            blockRequests.append(FixtureJSON.fields(tlv))
            guard blockIndex < pushes else { return [] }
            let chunk: Data = blockIndex == 0 ? Data([0xaa, 0xbb, 0xcc]) : Data([0xdd, 0xee, 0xff])
            var body = Data([fileId])
            body.append(contentsOf: [UInt8(0x00), UInt8(0x00), UInt8(0x00), UInt8(blockIndex * 3)])
            body.append(UInt8(0x00))
            body.append(chunk)
            blockIndex += 1
            return [HuaweiMessage(serviceID: 0x2c, commandID: 0x05, payload: body, wireData: Data())]
        case 0x06:
            completion = true
            return []
        default:
            return []
        }
    }
}

/// Scripted P2P peer: answers the ping, one data page per class, then either an empty data packet
/// or the documented acknowledgement without a data tag.
private final class P2PScript {
    enum SecondPage {
        case emptyData
        case ackWithoutData
    }

    private let secondPage: SecondPage
    private var pages: [String: Int] = [:]

    init(secondPage: SecondPage = .emptyData) {
        self.secondPage = secondPage
    }

    func respond(_ message: HuaweiMessage) throws -> [HuaweiMessage] {
        guard message.serviceID == 0x34, message.commandID == 0x01 else { return [] }
        let packet = try P2PPacket(plaintext(message.payload))
        switch packet.command {
        case 0x01:
            let reply = p2pFrame(command: 0x03, sequence: packet.sequence, code: 0xca,
                                 source: packet.destination, destination: packet.source)
            return [HuaweiMessage(serviceID: 0x34, commandID: 0x01, payload: reply, wireData: Data())]
        case 0x02:
            let classID = try classID(in: packet.data)
            let page = pages[String(classID), default: 0]
            pages[String(classID)] = page + 1
            if page == 0 {
                let reply = p2pDataFrame(sequence: packet.sequence, classID: classID,
                                         startMilliseconds: 1_700_000_000_000)
                return [HuaweiMessage(serviceID: 0x34, commandID: 0x01, payload: reply, wireData: Data())]
            }
            switch secondPage {
            case .emptyData:
                let reply = p2pFrame(
                    command: 0x03, sequence: packet.sequence, code: 0xcf,
                    source: packet.destination, destination: packet.source,
                    data: Data([0x01]) + HuaweiTLV.encode([
                        (0x01, Data([0x01])),
                        (0x02, minimalBytes(classID)),
                    ])
                )
                return [HuaweiMessage(serviceID: 0x34, commandID: 0x01, payload: reply, wireData: Data())]
            case .ackWithoutData:
                let reply = p2pFrame(
                    command: 0x03, sequence: packet.sequence, code: 0xcf,
                    source: packet.destination, destination: packet.source
                )
                return [HuaweiMessage(serviceID: 0x34, commandID: 0x01, payload: reply, wireData: Data())]
            }
        default:
            return []
        }
    }

    /// The data channel seals every `send`; the fixture channel uses the fixed key 0x11 × 16 with
    /// CBC support type 0, so the peer can unwrap it without touching the client cipher.
    private func plaintext(_ payload: Data) -> Data {
        guard HuaweiEnvelopeCipher.isEncryptedEnvelope(payload) else { return payload }
        return (try? HuaweiTransactionCrypto.decryptEnvelope(
            payload: payload, key: Data(repeating: 0x11, count: 16), method: 0x00
        )) ?? payload
    }

    private func classID(in data: Data?) throws -> Int {        guard let data, data.first == 0x01 else { return 0 }
        let tlv = try HuaweiTLV.parse(Data(data.dropFirst()))
        return tlv.firstValue(for: 0x02).flatMap { value in
            value.reduce(0) { ($0 << 8) | Int($1) }
        } ?? 0
    }

    private func p2pFrame(command: UInt8, sequence: UInt16, code: Int, source: String, destination: String, data: Data? = nil) -> Data {
        var fields: [(tag: UInt8, value: Data)] = [
            (0x01, Data([command])),
            (0x02, FixtureJSON.be(Int(sequence), width: 2)),
            (0x03, Data(source.utf8)),
            (0x04, Data(destination.utf8)),
        ]
        if let data { fields.append((0x07, data)) }
        fields.append((0x08, FixtureJSON.be(code, width: 4)))
        return HuaweiTLV.encode(fields)
    }

    private func p2pDataFrame(sequence: UInt16, classID: Int, startMilliseconds: Int) -> Data {
        let valueID: Int
        let value: Double
        if classID == 400012 {
            valueID = 400012430
            value = 33.7
        } else {
            valueID = 500044831
            value = 42.5
        }
        let valueBox = HuaweiTLV.encode([
            (0x09, FixtureJSON.be(valueID, width: 4)),
            (0x0a, value.bitPattern.bigEndianData),
        ])
        let record = HuaweiTLV.encode([
            (0x05, FixtureJSON.be(startMilliseconds, width: 8)),
            (0x06, FixtureJSON.be(startMilliseconds + 60_000, width: 8)),
            (0x0c, FixtureJSON.be(startMilliseconds + 60_000, width: 8)),
            (0x87, HuaweiTLV.encode([(0x88, valueBox)])),
        ])
        let body = HuaweiTLV.encode([
            (0x01, Data([0x01])),
            (0x02, minimalBytes(classID)),
            (0x83, HuaweiTLV.encode([(0x84, record)])),
        ])
        var payload = Data([0x01])
        payload.append(body)
        return HuaweiTLV.encode([
            (0x01, Data([0x02])),
            (0x02, FixtureJSON.be(Int(sequence), width: 2)),
            (0x03, Data("hw.watch.health.filesync".utf8)),
            (0x04, Data("hw.unitedevice.datadictionarysync".utf8)),
            (0x05, Data("SystemApp".utf8)),
            (0x06, Data("UniteDeviceManagement".utf8)),
            (0x07, payload),
        ])
    }

    private func minimalBytes(_ value: Int) -> Data {
        var bytes: [UInt8] = []
        var remaining = value
        while remaining > 0 {
            bytes.insert(UInt8(remaining & 0xff), at: 0)
            remaining >>= 8
        }
        return Data(bytes.isEmpty ? [0] : bytes)
    }
}

private extension UInt64 {
    var bigEndianData: Data {
        var bits = bigEndian
        return withUnsafeBytes(of: &bits) { Data($0) }
    }
}

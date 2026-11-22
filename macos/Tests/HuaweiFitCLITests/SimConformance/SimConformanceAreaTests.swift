import Foundation
import XCTest
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

// Conformance checks for the remaining simulated areas: watchfaces, apps, music, activity, sleep,
// workouts and files. Each test replays the exported replies through the production reader and
// compares the decoded values with the simulator dataset. Workout samples/pace/SpO2/sections have
// no dataset values, so those checks assert the documented decode of the exported reply itself.
//
// Sources: docs/sim.md, docs/data/{activity,sleep,workouts,other,files}.md and Gadgetbridge
// `packets/{App,MusicControl,Watchface,Workout,FitnessData,FileDownloadService2C,
// FileDownloadService0A}.java`.

final class SimConformanceAreaTests: XCTestCase {
    func testWatchfacesSuiteConforms() throws {
        let suite = try SimFixtures.load("watchfaces")
        let dataset = try suite.dataset()
        let report = SimReport(area: "watchfaces")

        let parametersCase = try suite.require("watchface-parameters")
        let installedCase = try suite.require("installed-watchfaces")
        let namesCase = try suite.require("watchface-names")
        let watch = SimWatch()
        let script = SimScript()
        script.add([parametersCase, installedCase, namesCase])
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel

        let parameters = try HuaweiWatchfaceReader.parameters(using: channel)
        let expectedParameters = simDictionary(dataset["parameters"])
        report.string("parameters.maxVersion",
                      expected: simString(expectedParameters["maxVersion"]),
                      actual: parameters["maxVersion"] as? String)
        report.int("parameters.width",
                   expected: simInt(expectedParameters["width"]),
                   actual: parameters["width"] as? Int)
        report.int("parameters.height",
                   expected: simInt(expectedParameters["height"]),
                   actual: parameters["height"] as? Int)
        report.int("parameters.fileType",
                   expected: simInt(expectedParameters["fileType"]),
                   actual: parameters["fileType"] as? Int)
        report.int("parameters.sort",
                   expected: simInt(expectedParameters["sort"]),
                   actual: parameters["sort"] as? Int)
        report.string("parameters.otherVersions",
                      expected: simString(expectedParameters["otherVersions"]),
                      actual: parameters["otherVersions"] as? String)
        report.requestNote("request.27-01", expected: parametersCase, watch: watch,
                           reason: "the export asks with tag 01 only; the reader asks for 01–05, 0e, 0f")

        let faces = try HuaweiWatchfaceReader.installed(using: channel)
        let expectedFaces = dataset["faces"] as? [[String: Any]] ?? []
        report.int("faces.count", expected: expectedFaces.count, actual: faces.count)
        for (index, expected) in expectedFaces.enumerated() where index < faces.count {
            let face = faces[index]
            report.string("faces[\(index)].fileName",
                          expected: simString(expected["fileName"]),
                          actual: face["fileName"] as? String)
            report.string("faces[\(index)].version",
                          expected: simString(expected["version"]),
                          actual: face["version"] as? String)
            report.int("faces[\(index)].typeFlags",
                       expected: simInt(expected["typeFlags"]),
                       actual: face["type"] as? Int)
            report.int("faces[\(index)].expandedType",
                       expected: simInt(expected["expandedType"]),
                       actual: face["expandedType"] as? Int)
        }
        report.requestNote("request.27-02", expected: installedCase, watch: watch,
                           reason: "the export sends tag 01 only; the reader adds 06 = 3 (docs/data/other.md)")

        if let firstName = expectedFaces.first.flatMap({ simString($0["fileName"]) }) {
            let names = try HuaweiWatchfaceReader.names(using: channel, faces: [["fileName": firstName]])
            report.int("names.count", expected: 1, actual: names.count)
            report.string("names.\(firstName)",
                          expected: expectedFaces.first.flatMap { simString($0["displayName"]) },
                          actual: names[firstName])
            report.requestNote("request.27-06", expected: namesCase, watch: watch,
                               reason: "the export sends 82/83/04 only; the reader adds 01 = 1 (docs/data/other.md)")
            report.note("the export records one 27/06 reply (face001); the dataset's other display names have no reply to replay")
        }

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testAppsSuiteConforms() throws {
        let suite = try SimFixtures.load("apps")
        let dataset = try suite.dataset()
        let report = SimReport(area: "apps")

        let parametersCase = try suite.require("app-parameters")
        let installedCase = try suite.require("installed-apps")
        let watch = SimWatch()
        let script = SimScript()
        script.add([parametersCase, installedCase])
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel

        let platform = simDictionary(dataset["platform"])
        let parameters = try HuaweiAppReader.parameters(using: channel)
        report.int("parameters.type",
                   expected: simInt(platform["platformType"]),
                   actual: parameters["type"] as? Int)
        report.int("parameters.osApiLevel",
                   expected: simInt(platform["osApiLevel"]),
                   actual: parameters["osApiLevel"] as? Int)
        report.string("parameters.osVersion",
                      expected: simString(platform["osVersion"]),
                      actual: parameters["osVersion"] as? String)
        report.string("parameters.screenShape",
                      expected: simString(platform["screenShape"]),
                      actual: parameters["screenShape"] as? String)
        report.int("parameters.width",
                   expected: simInt(platform["width"]),
                   actual: parameters["width"] as? Int)
        report.int("parameters.height",
                   expected: simInt(platform["height"]),
                   actual: parameters["height"] as? Int)
        report.int("parameters.buildLevel",
                   expected: simInt(platform["buildLevel"]),
                   actual: parameters["buildLevel"] as? Int)
        report.string("parameters.buildType",
                      expected: simString(platform["buildType"]),
                      actual: parameters["buildType"] as? String)
        report.requestNote("request.2A-06", expected: parametersCase, watch: watch,
                           reason: "the export sends tag 01 only; the reader and Gadgetbridge App.AppInfoParams.Request send 81")

        let apps = try HuaweiAppReader.installed(using: channel)
        let expectedApps = dataset["apps"] as? [[String: Any]] ?? []
        report.int("apps.count", expected: expectedApps.count, actual: apps.count)
        for (index, expected) in expectedApps.enumerated() where index < apps.count {
            let app = apps[index]
            report.string("apps[\(index)].package",
                          expected: simString(expected["package"]),
                          actual: app["package"] as? String)
            report.string("apps[\(index)].version",
                          expected: simString(expected["version"]),
                          actual: app["version"] as? String)
            report.int("apps[\(index)].size",
                       expected: simInt(expected["size"]),
                       actual: app["size"] as? Int)
            report.string("apps[\(index)].name",
                          expected: simString(expected["name"]),
                          actual: app["name"] as? String)
            report.int("apps[\(index)].installTime",
                       expected: simInt(expected["installTime"]),
                       actual: app["installTime"] as? Int)
            report.int("apps[\(index)].versionCode",
                       expected: simInt(expected["versionCode"]),
                       actual: app["versionCode"] as? Int)
            report.int("apps[\(index)].packageType",
                       expected: simInt(expected["packageType"]),
                       actual: app["packageType"] as? Int)
        }
        report.requestNote("request.2A-03", expected: installedCase, watch: watch,
                           reason: "the export sends tag 01 only; the reader and Gadgetbridge App.AppNames.Request send 81")

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testMusicSuiteConforms() throws {
        let suite = try SimFixtures.load("music")
        let dataset = try suite.dataset()
        let report = SimReport(area: "music")

        let infoCase = try suite.require("music-parameters")
        let tracksCase = try suite.require("music-tracks")
        let playlistsCase = try suite.require("music-playlists")
        let watch = SimWatch()
        let script = SimScript()
        script.add([infoCase, tracksCase, playlistsCase])
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel

        let output = try HuaweiMusicReader.read(using: channel)
        let capabilities = simDictionary(output["capabilities"])
        report.int("capabilities.availableSpace",
                   expected: simInt(dataset["availableSpace"]),
                   actual: capabilities["availableSpace"] as? Int)
        report.equal("capabilities.formatBits",
                     expected: simInt(dataset["formatBits"]).map { [$0] } ?? [],
                     actual: (capabilities["formatBits"] as? [Int]) ?? [])
        report.int("capabilities.maxMusicCount",
                   expected: simInt(dataset["maxCount"]),
                   actual: capabilities["maxMusicCount"] as? Int)
        report.int("capabilities.currentMusicCount",
                   expected: simInt(dataset["currentCount"]),
                   actual: capabilities["currentMusicCount"] as? Int)
        report.int("frameCount", expected: simInt(dataset["frameCount"]), actual: output["frameCount"] as? Int)
        report.requestNote("request.25-04", expected: infoCase, watch: watch,
                           reason: "the export sends tag 01 only; the reader and Gadgetbridge MusicControl.MusicInfoParams.Request send 01, 02, 03")

        let tracks = output["tracks"] as? [[String: Any]] ?? []
        report.expect(tracks.isEmpty, "tracks", "frameCount is 0, so no tracks were expected")
        report.expect(watch.requests(service: 0x25, command: 0x05).isEmpty, "request.25-05",
                      "the reader sent a track-list request although the watch reports no frames")
        report.note("the exported 25/05 case has no reply to decode for this dataset (frameCount 0), so it is unused")

        let playlists = output["playlists"] as? [[String: Any]] ?? []
        let expectedPlaylists = dataset["playlists"] as? [[String: Any]] ?? []
        report.int("playlists.count", expected: expectedPlaylists.count, actual: playlists.count)
        for (index, expected) in expectedPlaylists.enumerated() where index < playlists.count {
            let playlist = playlists[index]
            report.int("playlists[\(index)].id",
                       expected: simInt(expected["id"]),
                       actual: playlist["id"] as? Int)
            report.string("playlists[\(index)].name",
                          expected: simString(expected["name"]),
                          actual: playlist["name"] as? String)
            report.int("playlists[\(index)].frameCount",
                       expected: simInt(expected["frameCount"]),
                       actual: playlist["frameCount"] as? Int)
        }
        report.request("request.25-06", expected: playlistsCase, watch: watch)

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testActivitySuiteConforms() throws {
        let suite = try SimFixtures.load("activity")
        let dataset = try suite.dataset()
        let report = SimReport(area: "activity")

        let totalsCase = try suite.require("activity-totals")
        let countCase = try suite.require("activity-record-count")
        let recordCases = suite.named("activity-step-records")
        let since = Date(timeIntervalSince1970: TimeInterval(simInt(dataset["since"]) ?? 0))
        let until = Date(timeIntervalSince1970: TimeInterval(simInt(dataset["until"]) ?? 0))

        let watch = SimWatch()
        let script = SimScript()
        script.add([totalsCase, countCase] + recordCases)
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel

        let totals = try HuaweiActivityReader.totals(using: channel)
        let expectedTotals = simDictionary(dataset["totals"])
        report.int("totals.steps", expected: simInt(expectedTotals["steps"]), actual: totals["steps"] as? Int)
        report.int("totals.calories", expected: simInt(expectedTotals["calories"]), actual: totals["calories"] as? Int)
        report.int("totals.distanceMeters",
                   expected: simInt(expectedTotals["distanceMeters"]),
                   actual: totals["distanceMeters"] as? Int)
        report.request("request.07-03", expected: totalsCase, watch: watch)

        let expectedRecords = dataset["records"] as? [[String: Any]] ?? []
        let count = try HuaweiActivityReader.stepRecordCount(using: channel, since: since, until: until)
        report.int("recordCount", expected: expectedRecords.count, actual: count)
        report.request("request.07-0a", expected: countCase, watch: watch)

        let records = try HuaweiActivityReader.stepRecords(
            using: channel,
            count: recordCases.count,
            maxRecords: recordCases.count
        )
        report.int("records.count", expected: min(expectedRecords.count, recordCases.count), actual: records.count)
        for (index, expected) in expectedRecords.enumerated() where index < records.count && index < recordCases.count {
            checkActivityRecord(report, index: index, expected: expected, actual: records[index])
        }
        let sent = watch.requests(service: 0x07, command: 0x0b)
        for (index, fixtureCase) in recordCases.enumerated() where index < sent.count {
            report.equal("request.07-0b[\(index)]",
                         expected: SimHex.string(fixtureCase.requestPayload),
                         actual: SimHex.string(sent[index].payload))
        }
        report.note("the export contains 07/0B replies for record indexes 0 and 1 of \(expectedRecords.count); only those two are replayed")

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testSleepSuiteConforms() throws {
        let suite = try SimFixtures.load("sleep")
        let dataset = try suite.dataset()
        let report = SimReport(area: "sleep")

        let countCase = try suite.require("sleep-record-count")
        let recordCases = suite.named("sleep-record")
        let since = Date(timeIntervalSince1970: TimeInterval(simInt(dataset["since"]) ?? 0))
        let until = Date(timeIntervalSince1970: TimeInterval(simInt(dataset["until"]) ?? 0))
        let expectedRecords = dataset["records"] as? [[String: Any]] ?? []

        let watch = SimWatch()
        let script = SimScript()
        script.add([countCase] + recordCases)
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel

        let count = try HuaweiActivityReader.sleepRecordCount(using: channel, since: since, until: until)
        report.int("recordCount", expected: expectedRecords.count, actual: count)
        report.request("request.07-0c", expected: countCase, watch: watch)

        let records = try HuaweiActivityReader.sleepRecords(
            using: channel,
            count: recordCases.count,
            maxRecords: recordCases.count
        )
        report.int("records.count", expected: min(expectedRecords.count, recordCases.count), actual: records.count)
        for (index, expected) in expectedRecords.enumerated() where index < records.count && index < recordCases.count {
            let record = records[index]
            report.int("records[\(index)].index", expected: simInt(expected["index"]), actual: record["index"] as? Int)
            let expectedPeriods = expected["periods"] as? [[String: Any]] ?? []
            let periods = record["periods"] as? [[String: Any]] ?? []
            report.int("records[\(index)].periods.count", expected: expectedPeriods.count, actual: periods.count)
            for (position, expectedPeriod) in expectedPeriods.enumerated() where position < periods.count {
                let period = periods[position]
                let prefix = "records[\(index)].periods[\(position)]"
                report.int("\(prefix).typeCode",
                           expected: simInt(expectedPeriod["typeCode"]),
                           actual: period["typeCode"] as? Int)
                report.int("\(prefix).start", expected: simInt(expectedPeriod["start"]), actual: period["start"] as? Int)
                report.int("\(prefix).minutes",
                           expected: simInt(expectedPeriod["minutes"]),
                           actual: period["minutes"] as? Int)
                if let start = simInt(expectedPeriod["start"]),
                   let minutes = simInt(expectedPeriod["minutes"]) {
                    report.int("\(prefix).end", expected: start + minutes * 60, actual: period["end"] as? Int)
                }
                report.unexpectedKeys(prefix, actual: period,
                                      allowed: ["type", "typeCode", "start", "startISO", "minutes", "end", "endISO"])
            }
        }
        let sent = watch.requests(service: 0x07, command: 0x0d)
        for (index, fixtureCase) in recordCases.enumerated() where index < sent.count {
            report.equal("request.07-0d[\(index)]",
                         expected: SimHex.string(fixtureCase.requestPayload),
                         actual: SimHex.string(sent[index].payload))
        }
        report.note("the export contains 07/0D replies for record indexes 0 and 1 of \(expectedRecords.count); only those two are replayed")

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testWorkoutsSuiteConforms() throws {
        let suite = try SimFixtures.load("workouts")
        let dataset = try suite.dataset()
        let report = SimReport(area: "workouts")
        let expectedWorkouts = dataset["workouts"] as? [[String: Any]] ?? []

        let capabilityCase = try suite.require("workout-capability")
        let countCase = try suite.require("workout-count")
        let summaryCase = try suite.require("workout-summary")
        let samplesCase = try suite.require("workout-samples")
        let paceCase = try suite.require("workout-pace")
        let spo2Case = try suite.require("workout-spo2")
        let sectionsCase = try suite.require("workout-sections")

        // 17/15 capability
        let capabilityWatch = SimWatch()
        let capabilityScript = SimScript()
        capabilityScript.add(capabilityCase)
        capabilityWatch.handler = capabilityScript.consume
        let capabilityChannel = try makeSimChannel(capabilityWatch).channel
        let newSteps = try HuaweiWorkoutReader.supportsNewSteps(using: capabilityChannel)
        report.bool("supportsNewSteps", expected: simBool(dataset["supportsNewSteps"]), actual: newSteps)
        report.request("request.17-15", expected: capabilityCase, watch: capabilityWatch)

        // 17/07 count and number list, using the window the export encodes.
        let window = try workoutWindow(countCase.requestPayload)
        let countWatch = SimWatch()
        let countScript = SimScript()
        countScript.add(countCase)
        countWatch.handler = countScript.consume
        let countChannel = try makeSimChannel(countWatch).channel

        let numbers = try HuaweiWorkoutReader.numberList(
            using: countChannel,
            since: window.since,
            until: window.until
        )
        let expectedNumbers = expectedWorkouts.filter { workout in
            guard let start = simInt(workout["start"]), let end = simInt(workout["end"]) else { return false }
            return start >= Int(window.since.timeIntervalSince1970) && end <= Int(window.until.timeIntervalSince1970)
        }
        report.equal("numbers", expected: expectedNumbers.compactMap { simInt($0["number"]) }, actual: numbers.map(\.number))
        for item in numbers {
            guard let expected = expectedWorkouts.first(where: { simInt($0["number"]) == item.number }) else {
                report.fail("numbers.\(item.number)", expected: "a dataset workout", actual: "number \(item.number)")
                continue
            }
            let prefix = "numbers.\(item.number)"
            report.int("\(prefix).dataPageCount",
                       expected: simInt(expected["dataPageCount"]),
                       actual: item.dataCount)
            report.int("\(prefix).pacePageCount",
                       expected: simInt(expected["pacePageCount"]),
                       actual: item.paceCount)
            report.int("\(prefix).spo2PageCount",
                       expected: simInt(expected["spo2PageCount"]),
                       actual: item.spO2Count)
            report.int("\(prefix).sectionsPageCount",
                       expected: simInt(expected["sectionsPageCount"]),
                       actual: item.sectionsCount)
            let hasTrajectory = (simInt(expected["gpsPointCount"]) ?? 0) > 0
            report.bool("\(prefix).hasTrajectories", expected: hasTrajectory, actual: item.hasTrajectories)
        }
        report.request("request.17-07", expected: countCase, watch: countWatch)
        report.note("the export's 17/07 window (2023-11-07 to 2023-11-14) contains dataset workouts 36–43, not all \(expectedWorkouts.count)")

        let countAgain = SimWatch()
        let countAgainScript = SimScript()
        countAgainScript.add(countCase)
        countAgain.handler = countAgainScript.consume
        let countChannelAgain = try makeSimChannel(countAgain).channel
        let count = try HuaweiWorkoutReader.count(using: countChannelAgain, since: window.since, until: window.until)
        report.int("count", expected: expectedNumbers.count, actual: count)

        // 17/08 totals for workout 1
        let workout = try XCTUnwrap(expectedWorkouts.first(where: { simInt($0["number"]) == 1 }))
        let summaryWatch = SimWatch()
        let summaryScript = SimScript()
        summaryScript.add(summaryCase)
        summaryWatch.handler = summaryScript.consume
        let summaryChannel = try makeSimChannel(summaryWatch).channel
        let summary = try HuaweiWorkoutReader.totals(using: summaryChannel, number: 1)
        checkWorkoutSummary(report, expected: workout, actual: summary)
        report.request("request.17-08", expected: summaryCase, watch: summaryWatch)

        // 17/0A one sample page for workout 1
        let samplesWatch = SimWatch()
        let samplesScript = SimScript()
        samplesScript.add(samplesCase)
        samplesWatch.handler = samplesScript.consume
        let samplesChannel = try makeSimChannel(samplesWatch).channel
        let page = try HuaweiWorkoutReader.data(using: samplesChannel, number: 1, dataNumber: 0, newSteps: newSteps)
        let samples = page["samples"] as? [[String: Any]] ?? []
        report.int("samples.count", expected: 30, actual: samples.count)
        if let first = samples.first {
            report.int("samples[0].t", expected: 1_697_364_960, actual: first["t"] as? Int)
            report.int("samples[0].heartRate", expected: 0x6c, actual: first["heartRate"] as? Int)
            report.double("samples[0].speedMetersPerSecond", expected: 3.0,
                          actual: first["speedMetersPerSecond"] as? Double)
            report.double("samples[0].altitudeMeters", expected: 193.0,
                          actual: first["altitudeMeters"] as? Double)
        }
        if samples.count > 1 {
            let second = samples[1]
            report.int("samples[1].heartRate", expected: 0x6d, actual: second["heartRate"] as? Int)
            report.double("samples[1].speedMetersPerSecond", expected: 2.8,
                          actual: second["speedMetersPerSecond"] as? Double)
            report.double("samples[1].altitudeMeters", expected: 193.1,
                          actual: second["altitudeMeters"] as? Double)
        }
        report.request("request.17-0a", expected: samplesCase, watch: samplesWatch)
        report.note("workout sample values are not in the dataset; the asserted values are the documented decode of the exported reply, and the dataset only states dataPageCount")

        // 17/0C pace for workout 1, page 0
        let paceWatch = SimWatch()
        let paceScript = SimScript()
        paceScript.add(paceCase)
        paceWatch.handler = paceScript.consume
        let paceChannel = try makeSimChannel(paceWatch).channel
        let pace = try HuaweiWorkoutReader.pace(using: paceChannel, number: 1, count: 1)
        report.int("pace.count", expected: 10, actual: pace.count)
        if let first = pace.first {
            report.int("pace[0].distance", expected: 1, actual: first["distance"] as? Int)
            report.string("pace[0].unit", expected: "km", actual: first["unit"] as? String)
            report.int("pace[0].paceSeconds", expected: 0x16f, actual: first["paceSeconds"] as? Int)
            report.int("pace[0].pointIndex", expected: 0, actual: first["pointIndex"] as? Int)
            report.int("pace[0].correction", expected: 0, actual: first["correction"] as? Int)
        }
        if let last = pace.last {
            report.int("pace[9].paceSeconds", expected: 0x179, actual: last["paceSeconds"] as? Int)
            report.int("pace[9].pointIndex", expected: 0x0a8c, actual: last["pointIndex"] as? Int)
        }
        report.request("request.17-0c", expected: paceCase, watch: paceWatch)
        report.note("pace values are not in the dataset; the asserted values are the documented decode of the exported reply")

        // 17/14 SpO2 for workout 1, page 0
        let spo2Watch = SimWatch()
        let spo2Script = SimScript()
        spo2Script.add(spo2Case)
        spo2Watch.handler = spo2Script.consume
        let spo2Channel = try makeSimChannel(spo2Watch).channel
        let spo2 = try HuaweiWorkoutReader.spo2(using: spo2Channel, number: 1, count: 1)
        report.equal("spo2", expected: [
            ["interval": 300, "value": 96],
            ["interval": 600, "value": 99],
            ["interval": 900, "value": 94],
            ["interval": 1200, "value": 97],
        ], actual: spo2)
        report.request("request.17-14", expected: spo2Case, watch: spo2Watch)

        // 17/16 sections for workout 1, page 0
        let sectionsWatch = SimWatch()
        let sectionsScript = SimScript()
        sectionsScript.add(sectionsCase)
        sectionsWatch.handler = sectionsScript.consume
        let sectionsChannel = try makeSimChannel(sectionsWatch).channel
        let sections = try HuaweiWorkoutReader.sections(using: sectionsChannel, number: 1, count: 1)
        report.int("sections.count", expected: 6, actual: sections.count)
        if let first = sections.first {
            report.equal("sections[0]", expected: [
                "number": 1, "time": 0x165, "distance": 0x3e8, "pace": 0x173,
                "heartRate": 0x5d, "cadence": 0xad, "stepLength": 0x040f,
                "totalRise": 0x26, "totalDescend": 0x05, "groundContactTime": 0x00fb,
                "groundImpact": 3, "swingAngle": 0x33, "eversion": 0x08,
                "avgCadence": 0xb2, "intervalType": 1,
            ], actual: first)
        }
        report.request("request.17-16", expected: sectionsCase, watch: sectionsWatch)
        report.note("section and SpO2 values are not in the dataset; the asserted values are the documented decode of the exported reply")

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testFilesSuiteConforms() throws {
        let suite = try SimFixtures.load("files")
        let dataset = try suite.dataset()
        let report = SimReport(area: "files")
        let files = dataset["files"] as? [[String: Any]] ?? []

        let initCase = try suite.require("file-init")
        let infoCase = try suite.require("file-info")
        let blockCase = try suite.require("file-block")
        let completeCase = try suite.require("file-complete")

        // The exported 2C/01 request carries the simulator's sequence_data window.
        let initTLV = try HuaweiTLV.parse(initCase.requestPayload)
        let sinceSeconds = try XCTUnwrap(initTLV.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.int))
        let untilSeconds = try XCTUnwrap(initTLV.firstValue(for: 0x06).flatMap(HuaweiDataEncoding.int))
        let since = Date(timeIntervalSince1970: TimeInterval(sinceSeconds))
        let until = Date(timeIntervalSince1970: TimeInterval(untilSeconds))

        let initReply = try XCTUnwrap(initCase.replyPayloads.first)
        let initReplyTLV = try HuaweiTLV.parse(initReply)
        let reportedSize = initReplyTLV.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int)
        let datasetSize = files.first(where: { simString($0["name"]) == "sequence_data" }).flatMap { simInt($0["length"]) }
        report.int("sequenceData.length", expected: datasetSize, actual: reportedSize)

        // The export records block 0 only; replay it for every block so the transfer completes and
        // the header stripping can be checked. Full-file hashes are not replayable from the export.
        let push = try XCTUnwrap(blockCase.replyPayloads.first)
        let chunk = Data(push.dropFirst(6))
        report.int("fileBlock.chunkLength", expected: 64, actual: chunk.count)

        let watch = SimWatch()
        watch.handler = { request in
            switch (request.service, request.command) {
            case (0x2c, 0x01):
                return initCase.replyMessages
            case (0x2c, 0x03):
                return infoCase.replyMessages
            case (0x2c, 0x04):
                var body = Data([0x01, 0x00, 0x00, 0x00, 0x00, 0x00])
                body.append(chunk)
                return [HuaweiMessage(serviceID: 0x2c, commandID: 0x05, payload: body, wireData: Data())]
            case (0x2c, 0x06):
                return completeCase.replyMessages
            default:
                return []
            }
        }
        let channel = try makeSimChannel(watch).channel
        let data = try HuaweiFileDownloader.download(
            using: channel,
            name: "sequence_data",
            type: .sequenceData,
            since: since,
            until: until,
            dictID: 700013
        )
        report.int("downloaded.count", expected: datasetSize, actual: data.count)
        report.equal("downloaded.prefix",
                     expected: SimHex.string(chunk),
                     actual: SimHex.string(data.prefix(chunk.count)))
        report.request("request.2c-01", expected: initCase, watch: watch)

        let infoRequests = watch.requests(service: 0x2c, command: 0x03)
        if let infoRequest = infoRequests.first {
            let fields = try HuaweiTLV.parse(infoRequest.payload)
            report.equal("request.2c-03.fileId", expected: 1, actual: fields.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.int))
        } else {
            report.fail("request.2c-03", expected: "one 2c/03 request", actual: "none")
        }
        report.requestNote("request.2c-03.shape", expected: infoCase, watch: watch,
                           reason: "the export asks with the file id only; the reader also sends empty 02–05 tags (accepted by the simulator)")

        let blockRequests = watch.requests(service: 0x2c, command: 0x04)
        if let firstBlock = blockRequests.first {
            let fields = try HuaweiTLV.parse(firstBlock.payload)
            report.equal("request.2c-04.fileId", expected: 1,
                         actual: fields.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.int))
            report.equal("request.2c-04.dictID", expected: 700013,
                         actual: fields.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int))
            let exported = try HuaweiTLV.parse(blockCase.requestPayload)
            report.equal("request.2c-04.exportedFileId", expected:
                exported.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.int),
                actual: fields.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.int))
            report.note("2c/04: the export asks for 64 bytes (export sample block); the reader asks for the 1022-byte block size from 2c/03")
        } else {
            report.fail("request.2c-04", expected: "block requests", actual: "none")
        }

        let completeRequests = watch.requests(service: 0x2c, command: 0x06)
        report.equal("request.2c-06.count", expected: 1, actual: completeRequests.count)
        if let completed = completeRequests.first {
            report.equal("request.2c-06", expected: SimHex.string(completeCase.requestPayload),
                         actual: SimHex.string(completed.payload))
        }
        report.note("the export records one 2C/05 push (block 0), so the suite replays that block for the whole file; the dataset's sequence_data sha256 cannot be verified from the export")

        // Legacy 0A: init/parameters/info decode, then the documented per-block packet numbering.
        let legacyInitCase = try suite.require("legacy-init")
        let legacyParametersCase = try suite.require("legacy-parameters")
        let legacyInfoCase = try suite.require("legacy-info")
        let legacyBlockCase = try suite.require("legacy-block")
        let legacyInitTLV = try HuaweiTLV.parse(legacyInitCase.requestPayload)
        let legacyWindow = try HuaweiTLV.parse(
            try XCTUnwrap(legacyInitTLV.firstValue(for: 0x83))
        )
        let legacySinceSeconds = try XCTUnwrap(legacyWindow.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int))
        let legacyUntilSeconds = try XCTUnwrap(legacyWindow.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.int))
        let legacySince = Date(timeIntervalSince1970: TimeInterval(legacySinceSeconds))
        let legacyUntil = Date(timeIntervalSince1970: TimeInterval(legacyUntilSeconds))

        let legacyInfoTLV = try HuaweiTLV.parse(legacyInfoCase.requestPayload)
        let expectedLegacyName = try XCTUnwrap(legacyInfoTLV.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.string))
        let legacyInfoReply = try XCTUnwrap(legacyInfoCase.replyPayloads.first)
        let legacySize = try HuaweiTLV.parse(legacyInfoReply).firstValue(for: 0x02).flatMap(HuaweiDataEncoding.int)
        let datasetLegacySize = files.first(where: { simString($0["name"]) == expectedLegacyName })
            .flatMap { simInt($0["length"]) }
        report.int("sleepState.length", expected: datasetLegacySize, actual: legacySize)

        let legacyPush = try XCTUnwrap(legacyBlockCase.replyPayloads.first(where: { $0.first == 0x00 }))
        let legacyChunk = Data(legacyPush.dropFirst(1))
        let legacyResponder: (SimWatch.Request) -> [HuaweiMessage] = { request in
            switch (request.service, request.command) {
            case (0x0a, 0x01):
                return legacyInitCase.replyMessages
            case (0x0a, 0x02):
                return legacyParametersCase.replyMessages
            case (0x0a, 0x03):
                return legacyInfoCase.replyMessages
            case (0x0a, 0x04):
                // The simulator numbers 0A/05 packets from zero for every block.
                var body = Data([0x00])
                body.append(legacyChunk)
                return [
                    HuaweiMessage(serviceID: 0x0a, commandID: 0x04,
                                  payload: SimHex.data("7f04000186a0"), wireData: Data()),
                    HuaweiMessage(serviceID: 0x0a, commandID: 0x05, payload: body, wireData: Data()),
                ]
            default:
                return []
            }
        }

        let legacyWatch = SimWatch()
        legacyWatch.handler = legacyResponder
        let legacyChannel = try makeSimChannel(legacyWatch).channel
        do {
            _ = try HuaweiFileDownloader.downloadLegacy(
                using: legacyChannel,
                type: .sleepState,
                since: legacySince,
                until: legacyUntil,
                fileKind: 0x01
            )
            report.expect(false, "legacy.download", "expected the documented packet-number mismatch")
        } catch let error as HuaweiFileDownloadError {
            if case .fileMismatch = error {
                report.note("legacy 0A: the simulator numbers 0A/05 packets from zero per block (docs/data/files.md); the reader expects the number to keep increasing across blocks, so sleep_state.bin fails with a packet-number mismatch exactly as on the real Fit 4. Known Swift difference, sim is faithful.")
            } else {
                report.fail("legacy.download", expected: "fileMismatch", actual: String(describing: error))
            }
        } catch {
            report.fail("legacy.download", expected: "fileMismatch", actual: String(describing: error))
        }
        report.request("request.0a-01", expected: legacyInitCase, watch: legacyWatch)
        let legacyInfoRequest = legacyWatch.requests(service: 0x0a, command: 0x03).first
        report.equal("request.0a-03", expected: SimHex.string(legacyInfoCase.requestPayload),
                     actual: legacyInfoRequest.map { SimHex.string($0.payload) } ?? "none")

        // The reader's legacy TruSleep fallback surfaces exactly that failure.
        let fallbackWatch = SimWatch()
        fallbackWatch.handler = legacyResponder
        let fallbackChannel = try makeSimChannel(fallbackWatch).channel
        let fallback = HuaweiFileReader.readLegacyTruSleep(
            using: fallbackChannel,
            options: HuaweiFetchOptions(since: legacySince, until: legacyUntil, maxRecords: 10)
        )
        report.string("sleepLegacy.error", expected: HuaweiFileDownloadError.fileMismatch.localizedDescription,
                      actual: fallback["error"] as? String)
        report.note("the export records one 0A/05 push (128 bytes of sleep_state.bin); the second block reuses it only to reach the numbering check")

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    // MARK: - Detail checks

    private func checkActivityRecord(
        _ report: SimReport,
        index: Int,
        expected: [String: Any],
        actual: [String: Any]
    ) {
        report.int("records[\(index)].index", expected: simInt(expected["index"]), actual: actual["index"] as? Int)
        report.int("records[\(index)].baseTimestamp",
                   expected: simInt(expected["baseTimestamp"]),
                   actual: actual["baseTimestamp"] as? Int)
        let expectedSamples = expected["samples"] as? [[String: Any]] ?? []
        let samples = actual["samples"] as? [[String: Any]] ?? []
        report.int("records[\(index)].samples.count", expected: expectedSamples.count, actual: samples.count)
        for (position, expectedSample) in expectedSamples.enumerated() where position < samples.count {
            let sample = samples[position]
            let prefix = "records[\(index)].samples[\(position)]"
            report.int("\(prefix).timestamp", expected: simInt(expectedSample["timestamp"]), actual: sample["t"] as? Int)
            report.int("\(prefix).steps", expected: simInt(expectedSample["steps"]), actual: sample["steps"] as? Int)
            report.int("\(prefix).caloriesMillicalories",
                       expected: simInt(expectedSample["caloriesMillicalories"]),
                       actual: sample["kcalRaw"] as? Int)
            report.double("\(prefix).kcal",
                          expected: Double(simInt(expectedSample["caloriesMillicalories"]) ?? 0) / 1_000,
                          actual: sample["kcal"] as? Double)
            report.int("\(prefix).distanceMeters",
                       expected: simInt(expectedSample["distanceMeters"]),
                       actual: sample["m"] as? Int)
            report.int("\(prefix).heartRate", expected: simInt(expectedSample["heartRate"]), actual: sample["hr"] as? Int)
            report.int("\(prefix).spo2", expected: simInt(expectedSample["spo2"]), actual: sample["spo2"] as? Int)
            report.int("\(prefix).restingHeartRate",
                       expected: simInt(expectedSample["restingHeartRate"]),
                       actual: sample["rhr"] as? Int)
            report.unexpectedKeys(prefix, actual: sample,
                                  allowed: ["t", "steps", "kcal", "kcalRaw", "m", "hr", "spo2", "rhr"])
        }
    }

    private func checkWorkoutSummary(_ report: SimReport, expected: [String: Any], actual: [String: Any]) {
        report.int("summary.number", expected: simInt(expected["number"]), actual: actual["number"] as? Int)
        report.int("summary.status", expected: simInt(expected["status"]), actual: actual["status"] as? Int)
        report.int("summary.start", expected: simInt(expected["start"]), actual: actual["start"] as? Int)
        report.int("summary.end", expected: simInt(expected["end"]), actual: actual["end"] as? Int)
        report.int("summary.calories", expected: simInt(expected["calories"]), actual: actual["calories"] as? Int)
        report.int("summary.distanceMeters",
                   expected: simInt(expected["distanceMeters"]),
                   actual: actual["distanceMeters"] as? Int)
        report.int("summary.steps", expected: simInt(expected["steps"]), actual: actual["steps"] as? Int)
        report.int("summary.totalTime", expected: simInt(expected["totalTime"]), actual: actual["totalTime"] as? Int)
        report.int("summary.durationSeconds",
                   expected: simInt(expected["durationSeconds"]),
                   actual: actual["durationSeconds"] as? Int)
        report.double("summary.elevationGainMeters",
                      expected: Double(simInt(expected["elevationGainTenths"]) ?? 0) / 10,
                      actual: actual["elevationGainMeters"] as? Double)
        report.double("summary.elevationLossMeters",
                      expected: Double(simInt(expected["elevationLossTenths"]) ?? 0) / 10,
                      actual: actual["elevationLossMeters"] as? Double)
        report.double("summary.maxAltitudeMeters",
                      expected: Double(simInt(expected["maxAltitudeTenths"]) ?? 0) / 10,
                      actual: actual["maxAltitudeMeters"] as? Double)
        report.double("summary.minAltitudeMeters",
                      expected: Double(simInt(expected["minAltitudeTenths"]) ?? 0) / 10,
                      actual: actual["minAltitudeMeters"] as? Double)
        report.int("summary.minHeartRate",
                   expected: simInt(expected["minHeartRate"]),
                   actual: actual["minHeartRate"] as? Int)
        report.int("summary.maxHeartRate",
                   expected: simInt(expected["maxHeartRate"]),
                   actual: actual["maxHeartRate"] as? Int)
        report.int("summary.workoutLoad", expected: simInt(expected["workoutLoad"]), actual: actual["workoutLoad"] as? Int)
        report.double("summary.trainingEffectAerobic",
                      expected: Double(simInt(expected["aerobicEffectTenths"]) ?? 0) / 10,
                      actual: actual["trainingEffectAerobic"] as? Double)
        report.double("summary.trainingEffectAnaerobic",
                      expected: Double(simInt(expected["anaerobicEffectTenths"]) ?? 0) / 10,
                      actual: actual["trainingEffectAnaerobic"] as? Double)
        report.int("summary.maxMET", expected: simInt(expected["maxMet"]), actual: actual["maxMET"] as? Int)
        report.double("summary.vo2Max",
                      expected: simDouble(expected["vo2Max"]),
                      actual: actual["vo2MaxMlKgMin"] as? Double,
                      tolerance: 0.000_1)
        report.int("summary.recoveryTimeMinutes",
                   expected: simInt(expected["recoveryTimeMinutes"]),
                   actual: actual["recoveryTimeMinutes"] as? Int)
        report.int("summary.type", expected: simInt(expected["activityType"]), actual: actual["type"] as? Int)
    }

    /// Reads the since/until window from an exported `17/07` request payload.
    private func workoutWindow(_ payload: Data) throws -> (since: Date, until: Date) {
        let outer = try HuaweiTLV.parse(payload)
        let container = try HuaweiTLV.parse(try XCTUnwrap(outer.firstValue(for: 0x81)))
        let since = try XCTUnwrap(container.firstValue(for: 0x03).flatMap(HuaweiDataEncoding.int))
        let until = try XCTUnwrap(container.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int))
        return (
            Date(timeIntervalSince1970: TimeInterval(since)),
            Date(timeIntervalSince1970: TimeInterval(until))
        )
    }
}

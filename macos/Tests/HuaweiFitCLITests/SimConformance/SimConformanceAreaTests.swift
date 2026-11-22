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
        report.request("request.27-01", expected: parametersCase, watch: watch)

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
        report.request("request.27-02", expected: installedCase, watch: watch)

        let requestedFaces = expectedFaces.compactMap { expected -> [String: Any]? in
            guard let fileName = simString(expected["fileName"]) else { return nil }
            return ["fileName": fileName]
        }
        let names = try HuaweiWatchfaceReader.names(using: channel, faces: requestedFaces)
        report.int("names.count", expected: expectedFaces.count, actual: names.count)
        for expected in expectedFaces {
            guard let fileName = simString(expected["fileName"]) else { continue }
            report.string("names.\(fileName)",
                          expected: simString(expected["displayName"]),
                          actual: names[fileName])
        }
        report.request("request.27-06", expected: namesCase, watch: watch)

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
        report.request("request.2A-06", expected: parametersCase, watch: watch)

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
        report.request("request.2A-03", expected: installedCase, watch: watch)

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
        report.request("request.25-04", expected: infoCase, watch: watch)

        let tracks = output["tracks"] as? [[String: Any]] ?? []
        report.expect(tracks.isEmpty, "tracks", "frameCount is 0, so no tracks were expected")
        report.expect(watch.requests(service: 0x25, command: 0x05).isEmpty, "request.25-05.reader",
                      "the reader sent a track-list request although the watch reports no frames")

        // Ask for the exported 25/05 page directly so its shape and empty list are checked even
        // though the reader stops after the zero frame count.
        let pageWatch = SimWatch()
        let pageScript = SimScript()
        pageScript.add(tracksCase)
        pageWatch.handler = pageScript.consume
        let pageChannel = try makeSimChannel(pageWatch).channel
        let page = try HuaweiMusicReader.list(using: pageChannel, frame: 0, endIndex: 65_535)
        report.int("tracks.page.count", expected: 0, actual: page.items.count)
        report.request("request.25-05", expected: tracksCase, watch: pageWatch)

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
        report.equal("records.exported", expected: 10, actual: recordCases.count)
        report.expect(expectedRecords.count >= recordCases.count, "records.dataset",
                      "the dataset has \(expectedRecords.count) records, fewer than the 10 exported")
        for (index, fixtureCase) in recordCases.enumerated() where index < sent.count {
            report.equal("request.07-0b[\(index)]",
                         expected: SimHex.string(fixtureCase.requestPayload),
                         actual: SimHex.string(sent[index].payload))
        }
        report.equal("requests.07-0b.count", expected: recordCases.count, actual: sent.count)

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
        report.equal("records.exported", expected: 10, actual: recordCases.count)
        report.expect(expectedRecords.count >= recordCases.count, "records.dataset",
                      "the dataset has \(expectedRecords.count) records, fewer than the 10 exported")
        for (index, fixtureCase) in recordCases.enumerated() where index < sent.count {
            report.equal("request.07-0d[\(index)]",
                         expected: SimHex.string(fixtureCase.requestPayload),
                         actual: SimHex.string(sent[index].payload))
        }
        report.equal("requests.07-0d.count", expected: recordCases.count, actual: sent.count)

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
        report.equal("numbers.exported", expected: expectedWorkouts.count, actual: numbers.count)

        let countAgain = SimWatch()
        let countAgainScript = SimScript()
        countAgainScript.add(countCase)
        countAgain.handler = countAgainScript.consume
        let countChannelAgain = try makeSimChannel(countAgain).channel
        let count = try HuaweiWorkoutReader.count(using: countChannelAgain, since: window.since, until: window.until)
        report.int("count", expected: expectedNumbers.count, actual: count)

        let pages = simDictionary(dataset["pages"])
        let pageNumber = simInt(pages["workoutNumber"]) ?? 1
        let dataPages = pages["data"] as? [[String: Any]] ?? []
        let pacePages = (pages["pace"] as? [Any] ?? []).compactMap { $0 as? [[String: Any]] }
        let spo2Pages = (pages["spo2"] as? [Any] ?? []).compactMap { $0 as? [[String: Any]] }
        let sectionPages = (pages["sections"] as? [Any] ?? []).compactMap { $0 as? [[String: Any]] }

        // 17/08 totals for the dataset workout the export replays.
        let workout = try XCTUnwrap(expectedWorkouts.first(where: { simInt($0["number"]) == pageNumber }))
        let summaryWatch = SimWatch()
        let summaryScript = SimScript()
        summaryScript.add(summaryCase)
        summaryWatch.handler = summaryScript.consume
        let summaryChannel = try makeSimChannel(summaryWatch).channel
        let summary = try HuaweiWorkoutReader.totals(using: summaryChannel, number: pageNumber)
        checkWorkoutSummary(report, expected: workout, actual: summary)
        report.request("request.17-08", expected: summaryCase, watch: summaryWatch)

        // 17/0A one sample page for the replayed workout, compared with the dataset's page truth.
        let samplesWatch = SimWatch()
        let samplesScript = SimScript()
        samplesScript.add(samplesCase)
        samplesWatch.handler = samplesScript.consume
        let samplesChannel = try makeSimChannel(samplesWatch).channel
        let page = try HuaweiWorkoutReader.data(
            using: samplesChannel,
            number: pageNumber,
            dataNumber: 0,
            newSteps: newSteps
        )
        let samples = page["samples"] as? [[String: Any]] ?? []
        let expectedSamples = dataPages.first?["samples"] as? [[String: Any]] ?? []
        report.int("samples.count", expected: expectedSamples.count, actual: samples.count)
        for (index, expected) in expectedSamples.enumerated() where index < samples.count {
            let sample = samples[index]
            let prefix = "samples[\(index)]"
            report.int("\(prefix).t", expected: simInt(expected["timestamp"]), actual: sample["t"] as? Int)
            report.int("\(prefix).heartRate",
                       expected: simInt(expected["heartRate"]), actual: sample["heartRate"] as? Int)
            report.double("\(prefix).speedMetersPerSecond",
                          expected: Double(simInt(expected["speedTenthsMps"]) ?? 0) / 10,
                          actual: sample["speedMetersPerSecond"] as? Double,
                          tolerance: 0.05)
            report.double("\(prefix).altitudeMeters",
                          expected: Double(simInt(expected["altitudeTenthsM"]) ?? 0) / 10,
                          actual: sample["altitudeMeters"] as? Double,
                          tolerance: 0.05)
        }
        report.request("request.17-0a", expected: samplesCase, watch: samplesWatch)

        // 17/0C pace for the replayed workout, page 0.
        let paceWatch = SimWatch()
        let paceScript = SimScript()
        paceScript.add(paceCase)
        paceWatch.handler = paceScript.consume
        let paceChannel = try makeSimChannel(paceWatch).channel
        let pace = try HuaweiWorkoutReader.pace(using: paceChannel, number: pageNumber, count: 1)
        let expectedPace = pacePages.first ?? []
        report.int("pace.count", expected: expectedPace.count, actual: pace.count)
        for (index, expected) in expectedPace.enumerated() where index < pace.count {
            let block = pace[index]
            let prefix = "pace[\(index)]"
            report.int("\(prefix).distance", expected: simInt(expected["distance"]), actual: block["distance"] as? Int)
            let unit = simInt(expected["unit"]) == 0 ? "km" : "mile"
            report.string("\(prefix).unit", expected: unit, actual: block["unit"] as? String)
            report.int("\(prefix).paceSeconds",
                       expected: simInt(expected["paceSeconds"]), actual: block["paceSeconds"] as? Int)
            report.int("\(prefix).pointIndex",
                       expected: simInt(expected["pointIndex"]), actual: block["pointIndex"] as? Int)
            report.int("\(prefix).correction",
                       expected: simInt(expected["correction"]), actual: block["correction"] as? Int)
        }
        report.request("request.17-0c", expected: paceCase, watch: paceWatch)

        // 17/14 SpO2 for the replayed workout, page 0.
        let spo2Watch = SimWatch()
        let spo2Script = SimScript()
        spo2Script.add(spo2Case)
        spo2Watch.handler = spo2Script.consume
        let spo2Channel = try makeSimChannel(spo2Watch).channel
        let spo2 = try HuaweiWorkoutReader.spo2(using: spo2Channel, number: pageNumber, count: 1)
        let expectedSpo2 = (spo2Pages.first ?? []).map { point in
            ["interval": simInt(point["interval"]) ?? 0, "value": simInt(point["value"]) ?? 0]
        }
        report.equal("spo2", expected: expectedSpo2, actual: spo2)
        report.request("request.17-14", expected: spo2Case, watch: spo2Watch)

        // 17/16 sections for the replayed workout, page 0.
        let sectionsWatch = SimWatch()
        let sectionsScript = SimScript()
        sectionsScript.add(sectionsCase)
        sectionsWatch.handler = sectionsScript.consume
        let sectionsChannel = try makeSimChannel(sectionsWatch).channel
        let sections = try HuaweiWorkoutReader.sections(using: sectionsChannel, number: pageNumber, count: 1)
        let expectedSections = sectionPages.first ?? []
        report.int("sections.count", expected: expectedSections.count, actual: sections.count)
        for (index, expected) in expectedSections.enumerated() where index < sections.count {
            let section = sections[index]
            let prefix = "sections[\(index)]"
            report.int("\(prefix).number", expected: simInt(expected["number"]), actual: section["number"] as? Int)
            report.int("\(prefix).time", expected: simInt(expected["timeSeconds"]), actual: section["time"] as? Int)
            report.int("\(prefix).distance",
                       expected: simInt(expected["distanceMeters"]), actual: section["distance"] as? Int)
            report.int("\(prefix).pace", expected: simInt(expected["paceSeconds"]), actual: section["pace"] as? Int)
            report.int("\(prefix).heartRate",
                       expected: simInt(expected["heartRate"]), actual: section["heartRate"] as? Int)
            report.int("\(prefix).cadence", expected: simInt(expected["cadence"]), actual: section["cadence"] as? Int)
            report.int("\(prefix).stepLength",
                       expected: simInt(expected["stepLength"]), actual: section["stepLength"] as? Int)
            report.int("\(prefix).totalRise", expected: simInt(expected["totalRise"]), actual: section["totalRise"] as? Int)
            report.int("\(prefix).totalDescend",
                       expected: simInt(expected["totalDescend"]), actual: section["totalDescend"] as? Int)
            report.int("\(prefix).groundContactTime",
                       expected: simInt(expected["groundContactTime"]), actual: section["groundContactTime"] as? Int)
            report.int("\(prefix).groundImpact",
                       expected: simInt(expected["groundImpact"]), actual: section["groundImpact"] as? Int)
            report.int("\(prefix).swingAngle",
                       expected: simInt(expected["swingAngle"]), actual: section["swingAngle"] as? Int)
            report.int("\(prefix).eversion", expected: simInt(expected["eversion"]), actual: section["eversion"] as? Int)
            report.int("\(prefix).avgCadence",
                       expected: simInt(expected["averageCadence"]), actual: section["avgCadence"] as? Int)
            report.int("\(prefix).intervalType",
                       expected: simInt(expected["intervalType"]), actual: section["intervalType"] as? Int)
        }
        report.request("request.17-16", expected: sectionsCase, watch: sectionsWatch)

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testFilesSuiteConforms() throws {
        let suite = try SimFixtures.load("files")
        let dataset = try suite.dataset()
        let report = SimReport(area: "files")
        let files = dataset["files"] as? [[String: Any]] ?? []
        func fileTruth(_ name: String) -> [String: Any] {
            (files.first { simString($0["name"]) == name }) ?? [:]
        }

        // 2C/03 reports the block size the reader asks for in 2C/04 (1022 on the Fit 4).
        let infoCase = try suite.require("file-info")
        let infoReply = try XCTUnwrap(infoCase.replyPayloads.first)
        let blockSize = try XCTUnwrap(
            try HuaweiTLV.parse(infoReply).firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int)
        )
        report.int("blockSize", expected: 1022, actual: blockSize)

        let sequenceTruth = fileTruth("sequence_data")
        let sequence = try runNewSync(
            suite, label: "file", name: "sequence_data", type: .sequenceData,
            dictID: 700013, report: report
        )
        checkTransfer("sequence_data", truth: sequenceTruth, data: sequence, report: report)
        try checkBlockCoverage(
            suite.cases.filter { $0.name.hasPrefix("file-") && $0.name.contains("-block-") },
            blockSize: blockSize, length: simInt(sequenceTruth["length"]) ?? 0, report: report
        )

        let stressTruth = fileTruth("rrisqi_data.bin")
        let stress = try runNewSync(
            suite, label: "stress", name: "rrisqi_data.bin", type: .rri,
            dictID: 0, report: report
        )
        checkTransfer("rrisqi_data.bin", truth: stressTruth, data: stress, report: report)
        try checkBlockCoverage(
            suite.cases.filter { $0.name.hasPrefix("stress-") && $0.name.contains("-block-") },
            blockSize: blockSize, length: simInt(stressTruth["length"]) ?? 0, report: report
        )
        // Version 3584 is the observed file: the parser reports it and must not parse entries.
        let parsedStress = HuaweiFileParsers.parseStress(stress)
        report.int("stress.version", expected: 3584, actual: parsedStress["version"] as? Int)
        report.expect(parsedStress["entries"] == nil, "stress.entries",
                      "expected only version 3 to parse, got \(simDescribe(parsedStress["entries"]))")
        report.int("stress.fileSize", expected: stress.count, actual: parsedStress["fileSize"] as? Int)

        // GPS and PDR for two workouts: the first track and the longest one, every block.
        let tracks = dataset["tracks"] as? [[String: Any]] ?? []
        let tracked = tracks.filter { (simInt($0["gpsLength"]) ?? 0) > 0 }
        let longest = tracks.max { (simInt($0["gpsLength"]) ?? 0) < (simInt($1["gpsLength"]) ?? 0) }
        var chosen: [[String: Any]] = []
        if let longest { chosen.append(longest) }
        if let first = tracked.first,
           !chosen.contains(where: { simInt($0["workoutNumber"]) == simInt(first["workoutNumber"]) }) {
            chosen.append(first)
        }
        report.expect(chosen.count >= 2, "tracks.workouts",
                      "GPS/PDR coverage needs two workouts, got \(chosen.count)")

        for truth in chosen {
            guard let number = simInt(truth["workoutNumber"]) else { continue }
            let label = "gps-\(number)"
            let gps = try runNewSync(
                suite, label: label, name: "\(number)_gps.bin", type: .gps,
                dictID: 0, report: report
            )
            checkTransfer("\(number)_gps.bin", truth: truth, data: gps, report: report,
                          lengthKey: "gpsLength", hashKey: "gpsSha256")
            try checkBlockCoverage(
                suite.cases.filter { $0.name.hasPrefix(label + "-") && $0.name.contains("-block-") },
                blockSize: blockSize, length: simInt(truth["gpsLength"]) ?? 0, report: report
            )
            let parsed = HuaweiFileParsers.parseGPS(gps)
            let points = parsed["points"] as? [[String: Any]] ?? []
            report.bool("gps.\(number).altitudeSupported", expected: true,
                        actual: parsed["altitudeSupported"] as? Bool)
            report.int("gps.\(number).pointCount",
                       expected: simInt(truth["gpsPointsInFile"]), actual: points.count)
            report.int("gps.\(number).trackCount",
                       expected: (simInt(truth["gpsPointCount"]) ?? 1) - 1, actual: points.count)
            checkGPSPoint("gps.\(number).first", expected: truth["gpsFirstPoint"],
                          actual: points.first, report: report)
            checkGPSPoint("gps.\(number).last", expected: truth["gpsLastPoint"],
                          actual: points.last, report: report)

            report.expect((simInt(truth["pdrLength"]) ?? 0) > 0, "pdr.\(number).present",
                          "the selected workouts must both carry a PDR file")
            guard (simInt(truth["pdrLength"]) ?? 0) > 0 else { continue }
            let pdr = try runNewSync(
                suite, label: "pdr-\(number)", name: "\(number)_pdr.bin", type: .pdr,
                dictID: 0, report: report
            )
            checkTransfer("\(number)_pdr.bin", truth: truth, data: pdr, report: report,
                          lengthKey: "pdrLength", hashKey: "pdrSha256")
            try checkBlockCoverage(
                suite.cases.filter { $0.name.hasPrefix("pdr-\(number)-") && $0.name.contains("-block-") },
                blockSize: blockSize, length: simInt(truth["pdrLength"]) ?? 0, report: report
            )
            let pdrPoints = HuaweiFileParsers.parsePDR(pdr)["points"] as? [[String: Any]] ?? []
            report.int("pdr.\(number).pointCount",
                       expected: simInt(truth["pdrPointsInFile"]), actual: pdrPoints.count)
            checkPDRPoint("pdr.\(number).first", expected: truth["pdrFirstPoint"],
                          actual: pdrPoints.first, report: report)
            checkPDRPoint("pdr.\(number).last", expected: truth["pdrLastPoint"],
                          actual: pdrPoints.last, report: report)
        }

        // Legacy 0A: reassemble both files from every exported block and hash them. The responder
        // numbers 0A/05 packets from zero for every block (docs/data/files.md), so the reader's
        // packet counter disagrees on the second block; that failure is asserted below.
        let initCase = try suite.require("legacy-init")
        let initReply = try XCTUnwrap(initCase.replyPayloads.first)
        let names = (try HuaweiTLV.parse(initReply).firstValue(for: 0x01)
            .flatMap(HuaweiDataEncoding.string) ?? "").split(separator: ";").map(String.init)
        report.equal("legacy.names", expected: ["sleep_state.bin", "sleep_data.bin"], actual: names)

        let sleepStateTruth = fileTruth("sleep_state.bin")
        let sleepState = reassemble(suite, prefix: "legacy-sleep-state-", service: 0x0a)
        checkTransfer("sleep_state.bin", truth: sleepStateTruth, data: sleepState, report: report)
        let sleepDataTruth = fileTruth("sleep_data.bin")
        let sleepData = reassemble(suite, prefix: "legacy-sleep-data-", service: 0x0a)
        checkTransfer("sleep_data.bin", truth: sleepDataTruth, data: sleepData, report: report)

        let sleepStateBlocks = suite.cases.filter {
            $0.name.hasPrefix("legacy-sleep-state-") && $0.name.contains("-block-")
        }
        report.equal("legacy.sleep-state.blocks", expected: 3, actual: sleepStateBlocks.count)
        for (index, block) in sleepStateBlocks.enumerated() {
            let payloads = block.replyPayloads
            let commands = block.replyCommands
            let packets = (0..<min(payloads.count, commands.count))
                .filter { commands[$0] == 0x05 }
                .map { payloads[$0] }
            report.equal("legacy.sleep-state.block\(index).packets", expected: 2, actual: packets.count)
            report.equal("legacy.sleep-state.block\(index).packetNumbers",
                         expected: Array(0..<packets.count),
                         actual: packets.compactMap { $0.first.map(Int.init) })
        }

        // Drive the reader: it must fail with the documented packet-number mismatch.
        let legacyCases = suite.cases.filter { $0.name.hasPrefix("legacy-") }
        let legacyReplay = SimReplay(cases: legacyCases)
        let legacyChannel = try legacyReplay.channel()
        let legacyInit = try HuaweiTLV.parse(initCase.requestPayload)
        let legacySince = Date(timeIntervalSince1970: TimeInterval(
            (try HuaweiTLV.parse(try XCTUnwrap(legacyInit.firstValue(for: 0x83)))
                .firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int)) ?? 0))
        let legacyUntil = Date(timeIntervalSince1970: TimeInterval(
            (try HuaweiTLV.parse(try XCTUnwrap(legacyInit.firstValue(for: 0x83)))
                .firstValue(for: 0x05).flatMap(HuaweiDataEncoding.int)) ?? 0))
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
            report.expect(error == .fileMismatch, "legacy.download",
                          "expected fileMismatch, got \(error)")
        } catch {
            report.fail("legacy.download", expected: "fileMismatch", actual: String(describing: error))
        }
        let exportedLegacyRequests = legacyCases.map { SimHex.string($0.requestPayload) }
        report.expect(!legacyReplay.sent.isEmpty && Array(exportedLegacyRequests.prefix(legacyReplay.sent.count)) == legacyReplay.sent,
                      "legacy.requests",
                      "the reader's requests no longer match the exported legacy cases")
        report.equal("legacy.requests.count", expected: 5, actual: legacyReplay.sent.count)
        report.expect(legacyReplay.unmatched.isEmpty, "legacy.unmatched",
                      "the reader sent requests with no exported case: \(legacyReplay.unmatched)")

        // The TruSleep fallback surfaces exactly that failure.
        let fallbackWatch = SimWatch()
        let fallbackScript = SimScript()
        fallbackScript.add(legacyCases)
        fallbackWatch.handler = fallbackScript.consume
        let fallbackChannel = try makeSimChannel(fallbackWatch).channel
        let fallback = HuaweiFileReader.readLegacyTruSleep(
            using: fallbackChannel,
            options: HuaweiFetchOptions(since: legacySince, until: legacyUntil, maxRecords: 10)
        )
        report.string("sleepLegacy.error",
                      expected: HuaweiFileDownloadError.fileMismatch.localizedDescription,
                      actual: fallback["error"] as? String)

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    /// Downloads one exported 2C transfer and compares every request the reader sent with the
    /// exported cases (so a request-shape change fails, not just a value mismatch).
    private func runNewSync(
        _ suite: SimSuite,
        label: String,
        name: String,
        type: HuaweiFileType,
        dictID: Int,
        report: SimReport
    ) throws -> Data {
        let cases = suite.cases.filter { $0.name.hasPrefix("\(label)-") }
        let initCase = try XCTUnwrap(cases.first { $0.name == "\(label)-init" })
        let initTLV = try HuaweiTLV.parse(initCase.requestPayload)
        let since = Date(timeIntervalSince1970: TimeInterval(
            initTLV.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.int) ?? 0))
        let until = Date(timeIntervalSince1970: TimeInterval(
            initTLV.firstValue(for: 0x06).flatMap(HuaweiDataEncoding.int) ?? 0))
        let replay = SimReplay(cases: cases)
        let channel = try replay.channel()
        let data = try HuaweiFileDownloader.download(
            using: channel, name: name, type: type,
            since: since, until: until, dictID: dictID
        )
        report.expect(replay.unmatched.isEmpty, "\(label).unmatched",
                      "the reader sent requests with no exported case: \(replay.unmatched)")
        report.equal("\(label).requests",
                     expected: cases.map { SimHex.string($0.requestPayload) },
                     actual: replay.sent)
        return data
    }

    /// Concatenates the exported data pushes of every block of one legacy transfer.
    private func reassemble(
        _ suite: SimSuite,
        prefix: String,
        service: UInt8
    ) -> Data {
        var data = Data()
        for item in suite.cases where item.name.hasPrefix(prefix) && item.name.contains("-block-") {
            let services = item.replyServices
            let commands = item.replyCommands
            let payloads = item.replyPayloads
            for index in 0..<min(services.count, min(commands.count, payloads.count))
            where services[index] == service && commands[index] == 0x05 {
                data.append(payloads[index].dropFirst(1))
            }
        }
        return data
    }

    private func checkTransfer(
        _ field: String,
        truth: [String: Any],
        data: Data,
        report: SimReport,
        lengthKey: String = "length",
        hashKey: String = "sha256"
    ) {
        report.int("\(field).length", expected: simInt(truth[lengthKey]), actual: data.count)
        report.string("\(field).sha256", expected: simString(truth[hashKey]),
                      actual: simSha256Hex(data))
    }

    /// Every exported block request must be contiguous and cover exactly the file.
    private func checkBlockCoverage(
        _ cases: [SimCase],
        blockSize: Int,
        length: Int,
        report: SimReport
    ) throws {
        var offset = 0
        for (index, item) in cases.enumerated() {
            let tlv = try HuaweiTLV.parse(item.requestPayload)
            let exportedOffset = tlv.firstValue(for: 0x02).flatMap(HuaweiDataEncoding.int)
            let size = tlv.firstValue(for: 0x03).flatMap(HuaweiDataEncoding.int) ?? 0
            report.int("block[\(index)].offset", expected: offset, actual: exportedOffset)
            report.expect(size <= blockSize && size > 0, "block[\(index)].size",
                          "asked for \(size) bytes with block size \(blockSize)")
            offset += size
        }
        report.int("coverage", expected: length, actual: offset)
    }

    // MARK: - Detail checks

    /// Compares one decoded GPS point with the dataset truth.
    ///
    /// `HuaweiFileParsers.parseGPS` initialises its radian accumulator from the header origin and
    /// then adds `origin / R` a second time, which is a constant ~1 m offset. That is the frozen
    /// Swift reader's documented quirk, so the conformance check allows 2 m.
    private func checkGPSPoint(
        _ field: String,
        expected: Any?,
        actual: [String: Any]?,
        report: SimReport
    ) {
        guard let expected = expected as? [String: Any], let actual else {
            report.fail(field, expected: expected, actual: actual)
            return
        }
        let latitude = simDouble(expected["latitudeDegrees"]) ?? 0
        let longitude = simDouble(expected["longitudeDegrees"]) ?? 0
        let decodedLatitude = simDouble(actual["latitude"]) ?? 0
        let decodedLongitude = simDouble(actual["longitude"]) ?? 0
        let deltaLatitude = (decodedLatitude - latitude) * 111_320
        let deltaLongitude = (decodedLongitude - longitude) * 111_320 * cos(latitude * .pi / 180)
        let offset = (deltaLatitude * deltaLatitude + deltaLongitude * deltaLongitude).squareRoot()
        report.expect(offset <= 2.0, "\(field).offsetMeters",
                      String(format: "%.3f m from the dataset point", offset))
        report.int("\(field).t", expected: simInt(expected["timestamp"]), actual: actual["t"] as? Int)
        report.bool("\(field).paused", expected: simBool(expected["paused"]), actual: actual["pause"] as? Bool)
        if let altitude = simDouble(expected["altitudeMeters"]) {
            // The file stores whole metres.
            report.double("\(field).altitude", expected: altitude,
                          actual: actual["altitude"] as? Double, tolerance: 0.5)
        }
    }

    private func checkPDRPoint(
        _ field: String,
        expected: Any?,
        actual: [String: Any]?,
        report: SimReport
    ) {
        guard let expected = expected as? [String: Any], let actual else {
            report.fail(field, expected: expected, actual: actual)
            return
        }
        report.int("\(field).t", expected: simInt(expected["timestamp"]), actual: actual["t"] as? Int)
        report.double("\(field).yawDegrees", expected: simDouble(expected["yawDegrees"]),
                      actual: actual["yawDegrees"] as? Double, tolerance: 0.01)
        report.double("\(field).distanceMeters", expected: simDouble(expected["distanceMeters"]),
                      actual: actual["distanceMeters"] as? Double, tolerance: 0.05)
        report.int("\(field).quality", expected: simInt(expected["quality"]), actual: actual["quality"] as? Int)
    }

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

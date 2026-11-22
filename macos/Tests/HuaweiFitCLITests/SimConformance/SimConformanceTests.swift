import Foundation
import XCTest
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

// Conformance checks that feed the simulator's exported replies (fixtures/sim/*.json) to the same
// Swift readers the CLI uses, then compare the decoded result with the simulator dataset.
// One test per area; every mismatch is collected so the coordinator sees the whole area at once.
//
// Sources: docs/sim.md, docs/data/{capabilities,other,p2p}.md, Gadgetbridge
// `devices/huawei/packets/{DeviceConfig,P2P}.java` and `service/devices/huawei/HuaweiP2PDataDictionarySyncService.java`.

final class SimConformanceTests: XCTestCase {
    func testExportedSuitesCoverEveryArea() throws {
        let onDisk = try FileManager.default
            .contentsOfDirectory(atPath: SimFixtures.root.path)
            .filter { $0.hasSuffix(".json") }
            .map { String($0.dropLast(".json".count)) }
            .sorted()
        XCTAssertEqual(onDisk, SimFixtures.areas.sorted(), "fixtures/sim does not match SimFixtures.areas")
        for area in SimFixtures.areas {
            let suite = try SimFixtures.load(area)
            XCTAssertFalse(suite.cases.isEmpty, "sim.\(area) has no cases")
            XCTAssertNoThrow(try suite.dataset(), "sim.\(area) has no dataset case")
        }
    }

    func testCapabilitiesSuiteConforms() throws {
        let suite = try SimFixtures.load("capabilities")
        let dataset = try suite.dataset()
        let report = SimReport(area: "capabilities")

        // 01/02 supported services
        let servicesCase = try suite.require("supported-services")
        let servicesReply = try XCTUnwrap(servicesCase.replyPayloads.first)
        let services = try HuaweiCapabilityDiscovery.parseSupportedServices(servicesReply)
        report.equal(
            "services",
            expected: simIntArray(dataset["services"]).sorted(),
            actual: services.map { Int($0) }.sorted()
        )
        report.equal(
            "request.01-02",
            expected: SimHex.string(servicesCase.requestPayload),
            actual: SimHex.string(HuaweiCapabilityDiscovery.supportedServicesRequestPayload())
        )

        // 01/03 supported commands (the export asks about 0x01 and 0x1a only)
        let commandsCase = try suite.require("supported-commands")
        let commandsReply = try XCTUnwrap(commandsCase.replyPayloads.first)
        let requested = try requestedServices(in: commandsCase.requestPayload)
        let parsedCommands = try HuaweiCapabilityDiscovery.parseSupportedCommands(
            commandsReply,
            requestedServices: requested,
            strict: false
        )
        let datasetCommands = simDictionary(dataset["commands"])
        var expectedCommands: [String: [Int]] = [:]
        for service in requested {
            let key = String(format: "0x%02x", service)
            expectedCommands[key] = simIntArray(datasetCommands[key]).sorted()
        }
        var actualCommands: [String: [Int]] = [:]
        for (service, commands) in parsedCommands {
            actualCommands[String(format: "0x%02x", service)] = commands.map { Int($0) }.sorted()
        }
        report.equal("commands.services", expected: expectedCommands.keys.sorted(), actual: actualCommands.keys.sorted())
        for key in expectedCommands.keys.sorted() {
            report.equal("commands.\(key)", expected: expectedCommands[key], actual: actualCommands[key])
        }
        // Gadgetbridge (DeviceConfig.SupportedCommands.Request.serialize) wraps every service in one
        // 0x81 container; the export wraps each service in its own 0x81. Compare the semantic
        // request (service/command pairs) rather than the container framing.
        let exportedRequests = try commandRequests(in: commandsCase.requestPayload)
        let readerCommandPayload = try HuaweiCapabilityDiscovery.supportedCommandsRequestPayload(for: requested)
        let readerRequests = try commandRequests(in: readerCommandPayload)
        report.equal("request.01-03", expected: exportedRequests, actual: readerRequests)
        if commandsCase.requestPayload != readerCommandPayload {
            report.note("01/03: the export wraps each service in its own 0x81 container; the reader and Gadgetbridge's DeviceConfig.SupportedCommands.Request.serialize use one 0x81 for all services (sim-export framing difference, same service/command pairs)")
        }

        // 01/37 expanded capabilities
        let expandedCase = try suite.require("expanded-capabilities")
        let expandedReply = try XCTUnwrap(expandedCase.replyPayloads.first)
        let expanded = try HuaweiCapabilityDiscovery.parseExpandedCapabilities(expandedReply)
        report.equal(
            "expandedBits",
            expected: simIntArray(dataset["expandedBits"]).sorted(),
            actual: expanded.map { Int($0) }.sorted()
        )
        report.equal(
            "request.01-37",
            expected: SimHex.string(expandedCase.requestPayload),
            actual: SimHex.string(HuaweiCapabilityDiscovery.expandCapabilitiesRequestPayload())
        )

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testDeviceSuiteConforms() throws {
        let suite = try SimFixtures.load("device")
        let dataset = try suite.dataset()
        let report = SimReport(area: "device")

        let infoCase = try suite.require("product-information")
        let batteryCase = try suite.require("battery")
        let settingsCase = try suite.require("file-sync-flags")
        let wearCase = try suite.require("wear-status")
        let connectCase = try suite.require("connect-status")

        let watch = SimWatch()
        let script = SimScript()
        script.add([infoCase, batteryCase, settingsCase, wearCase, connectCase])
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel

        // 01/07 product information
        let product = try HuaweiDeviceReader.productInformation(using: channel)
        report.string("productInformation.hardwareVersion",
                      expected: simString(dataset["hardwareVersion"]),
                      actual: product["hardwareVersion"] as? String)
        report.string("productInformation.firmwareVersion",
                      expected: simString(dataset["firmwareVersion"]),
                      actual: product["softwareVersion"] as? String)
        report.string("productInformation.serialNumber",
                      expected: simString(dataset["serialNumber"]),
                      actual: product["serialNumber"] as? String)
        report.string("productInformation.productModel",
                      expected: simString(dataset["productModel"]),
                      actual: product["productModel"] as? String)
        report.string("productInformation.packageName",
                      expected: simString(dataset["packageName"]),
                      actual: product["packageName"] as? String)
        report.string("productInformation.deviceName",
                      expected: simString(dataset["deviceName"]),
                      actual: product["deviceName"] as? String)
        report.int("productInformation.regionCode",
                   expected: simInt(dataset["regionCode"]),
                   actual: product["regionCode"] as? Int)
        report.int("productInformation.otaSignatureLength",
                   expected: simInt(dataset["otaSignatureLength"]),
                   actual: product["otaSignatureLength"] as? Int)
        report.expect(product["errorCode"] == nil, "productInformation.errorCode",
                      "the simulator answered with result \(String(describing: product["errorCode"]))")
        report.request("request.01-07", expected: infoCase, watch: watch)

        // 01/08 battery
        let battery = try HuaweiDeviceReader.battery(using: channel)
        report.int("battery.level", expected: simInt(dataset["batteryLevel"]), actual: battery["level"] as? Int)
        report.equal("battery.componentLevels",
                     expected: simIntArray(dataset["componentLevels"]),
                     actual: (battery["componentLevels"] as? [Int]) ?? [])
        report.equal("battery.componentStatus",
                     expected: simIntArray(dataset["componentStatus"]),
                     actual: (battery["componentStatus"] as? [Int]) ?? [])
        report.request("request.01-08", expected: batteryCase, watch: watch)

        // 01/31 file-sync flags. Expected values come from the exported reply (tag 02 = 0x0e,
        // tag 03 = firmware) and docs/data/files.md: bit 1 truSleep, bit 2 RRI, bit 3 GPS.
        let settings = try HuaweiDeviceReader.settingRelated(using: channel)
        report.int("syncSettings.raw", expected: 0x0e, actual: settings["raw"] as? Int)
        report.bool("syncSettings.truSleepNewSync", expected: true, actual: settings["truSleepNewSync"] as? Bool)
        report.bool("syncSettings.rriNewSync", expected: true, actual: settings["rriNewSync"] as? Bool)
        report.bool("syncSettings.gpsNewSync", expected: true, actual: settings["gpsNewSync"] as? Bool)
        report.string("syncSettings.smartWatchVersion",
                      expected: "SIM-1.0.0.1",
                      actual: settings["smartWatchVersion"] as? String)
        report.request("request.01-31", expected: settingsCase, watch: watch)
        report.note("the device dataset has no file-sync fields; 01/31 is checked against the exported reply")

        // 01/3D wear status and 01/35 connect status. Gadgetbridge does not decode either, so the
        // Swift reader reports tag/length/value; compare that view with the exported reply.
        let wear = try HuaweiDeviceReader.wearStatus(using: channel)
        report.equal("wearStatus.tlv", expected: [
            ["tag": "0x01", "length": 1, "value": 0],
            ["tag": "0x02", "length": 2, "value": 0x0102],
        ], actual: wear["tlv"])
        report.request("request.01-3d", expected: wearCase, watch: watch)

        let connect = try HuaweiDeviceReader.connectStatus(using: channel)
        report.equal("connectStatus.tlv", expected: [
            ["tag": "0x01", "length": 1, "value": 1],
        ], actual: connect["tlv"])
        report.request("request.01-35", expected: connectCase, watch: watch)
        report.note("the device dataset has no wear/connect status fields; those replies are checked structurally")

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testAlarmsSuiteConforms() throws {
        let suite = try SimFixtures.load("alarms")
        let dataset = try suite.dataset()
        let report = SimReport(area: "alarms")
        let capabilities = try SimFixtures.capabilities()

        let eventsCase = try suite.require("event-alarms")
        let smartCase = try suite.require("smart-alarm")
        let watch = SimWatch()
        let script = SimScript()
        script.add([eventsCase, smartCase])
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel

        let output = try HuaweiAlarmReader.read(using: channel, capabilities: capabilities)
        let events = output["eventAlarms"] as? [[String: Any]] ?? []
        report.int("eventAlarms.count",
                   expected: simInt(dataset["eventAlarms"]),
                   actual: events.count)
        report.expect(events.isEmpty, "eventAlarms", "expected no event alarms, got \(events.count)")
        report.bool("smartAlarmAdvertised",
                    expected: simBool(dataset["smartAlarmAdvertised"]),
                    actual: capabilities.supports(0x04, in: 0x08))
        report.expect(output["smartAlarm"] == nil, "smartAlarm",
                      "the reader requested 08/04 although the capability is not advertised")
        report.request("request.08-03", expected: eventsCase, watch: watch)
        report.note("08/04 is not advertised so the reader never asks for it; the exported smart-alarm case is unused here")

        // The exported 08/04 reply is the Fit 4 no-data result. Asking directly must surface it.
        let directWatch = SimWatch()
        let directScript = SimScript()
        directScript.add(smartCase)
        directWatch.handler = directScript.consume
        let directChannel = try makeSimChannel(directWatch).channel
        do {
            _ = try HuaweiAlarmReader.smartAlarm(using: directChannel)
            report.expect(false, "smartAlarm.error", "expected the simulator's no-data result, got a value")
        } catch let error as HuaweiDataError {
            if case .watchError(let code, _) = error {
                report.int("smartAlarm.errorCode", expected: 0x0001_E079, actual: Int(code))
            } else {
                report.fail("smartAlarm.error", expected: "watchError(0x1e079)", actual: String(describing: error))
            }
        } catch {
            report.fail("smartAlarm.error", expected: "watchError(0x1e079)", actual: String(describing: error))
        }

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testContactsSuiteConforms() throws {
        let suite = try SimFixtures.load("contacts")
        let dataset = try suite.dataset()
        let report = SimReport(area: "contacts")
        let capabilities = try SimFixtures.capabilities()

        report.bool("serviceAdvertised",
                    expected: simBool(dataset["serviceAdvertised"]),
                    actual: capabilities.supportsService(0x03))

        let watch = SimWatch()
        watch.handler = { _ in [] }
        let channel = try makeSimChannel(watch).channel
        do {
            _ = try HuaweiContactsReader.read(using: channel, capabilities: capabilities)
            report.expect(false, "read", "expected the reader to refuse unadvertised 0x03")
        } catch let error as HuaweiDataError {
            if case .unsupported = error {} else {
                report.fail("read", expected: "unsupported", actual: String(describing: error))
            }
        } catch {
            report.fail("read", expected: "unsupported", actual: String(describing: error))
        }

        // The dataset's maxContacts is a simulator constant; docs/sim.md documents that the
        // unadvertised service answers the no-data result, which is exactly what is on the wire.
        let capacityCase = try suite.require("contact-capacity")
        let directWatch = SimWatch()
        let directScript = SimScript()
        directScript.add(capacityCase)
        directWatch.handler = directScript.consume
        let directChannel = try makeSimChannel(directWatch).channel
        do {
            let reply = try directChannel.request(
                serviceID: 0x03,
                commandID: 0x02,
                payload: capacityCase.requestPayload
            )
            let tlv = try HuaweiTLV.parse(reply.payload)
            let code = tlv.firstValue(for: 0x7f).flatMap(HuaweiDataEncoding.int)
            report.int("contactCapacity.errorCode", expected: 0x0001_E079, actual: code)
            report.note("the dataset records maxContacts=\(simInt(dataset["maxContacts"]) ?? -1) but 0x03 is unadvertised, so 03/02 answers the no-data result (docs/sim.md)")
        } catch {
            report.fail("contactCapacity.error", expected: "a no-data reply", actual: String(describing: error))
        }

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    func testP2PSuiteConforms() throws {
        let suite = try SimFixtures.load("p2p")
        let dataset = try suite.dataset()
        let report = SimReport(area: "p2p")

        let pingCase = try suite.require("p2p-ping")
        let dictionaryCase = try suite.require("p2p-dictionary-request")

        // The exported ping reply, decoded by the reader's packet parser.
        let pingReply = try XCTUnwrap(pingCase.replyPayloads.first)
        let pingPacket = try P2PPacket(pingReply)
        report.int("pingReply.command", expected: 0x03, actual: Int(pingPacket.command))
        report.int("pingReply.sequence", expected: 1, actual: Int(pingPacket.sequence))
        report.int("pingReply.code", expected: simInt(dataset["pingCode"]), actual: pingPacket.code)
        report.string("pingReply.source", expected: "hw.watch.health.filesync", actual: pingPacket.source)
        report.string("pingReply.destination", expected: "com.huawei.health", actual: pingPacket.destination)

        // The data request is acknowledged with command 3 and code 0xcf, without a data field.
        let dictionaryReply = try XCTUnwrap(dictionaryCase.replyPayloads.first)
        let ack = try P2PPacket(dictionaryReply)
        report.int("ack.command", expected: 0x03, actual: Int(ack.command))
        report.int("ack.code", expected: simInt(dataset["ackCode"]), actual: ack.code)
        report.expect(ack.data == nil, "ack.data", "the simulator ack carried \(ack.data?.count ?? 0) data bytes")

        // Dictionary classes and their capability gates.
        let classes = HuaweiP2PReader.classes
        report.equal("dictionaryClasses",
                     expected: simIntArray(dataset["dictionaryClasses"]),
                     actual: classes.map(\.id))
        report.int("skinTemperatureClass",
                   expected: simInt(dataset["skinTemperatureClass"]),
                   actual: classes.first(where: { $0.name == "skinTemperature" })?.id)
        report.int("hrvClass",
                   expected: simInt(dataset["hrvClass"]),
                   actual: classes.first(where: { $0.name == "hrv" })?.id)
        report.int("emotionClass",
                   expected: simInt(dataset["emotionClass"]),
                   actual: classes.first(where: { $0.name == "emotion" })?.id)
        report.int("sleepApneaClass",
                   expected: simInt(dataset["sleepApneaClass"]),
                   actual: classes.first(where: { $0.name == "sleepApnea" })?.id)
        let capabilities = try SimFixtures.capabilities()
        for dictionary in classes {
            guard let capability = dictionary.capability else { continue }
            // Bit 29 (skin temperature) is deliberately absent from the simulator's capability
            // map (crates/huawei-sim/src/dataset.rs), even though the p2p dataset still lists the
            // dictionary class, so the reader must skip it.
            let expected = capability != HuaweiExpandedCapability.temperature
            report.bool("gate.\(dictionary.name)", expected: expected,
                        actual: capabilities.hasExpandedCapability(capability))
        }
        report.note("the p2p dataset lists dictionary class 400012 (skin temperature) while the capabilities dataset omits expanded bit 29 by design; the reader's gate skips that class on this advertisement")

        // Drive the ping through the reader. Every class is capability-gated off so only the ping
        // is sent; the exported dictionary case is checked above instead of replaying pages the
        // export does not contain.
        let gated = HuaweiCapabilities(
            supportedServices: capabilities.supportedServices,
            supportedCommandsByService: capabilities.supportedCommandsByService,
            expandedCapabilityIDs: []
        )
        let watch = SimWatch()
        let script = SimScript()
        script.add(pingCase)
        watch.handler = script.consume
        let channel = try makeSimChannel(watch).channel
        let output = try HuaweiP2PReader.read(
            using: channel,
            capabilities: gated,
            options: HuaweiFetchOptions(
                since: Date(timeIntervalSince1970: 1_700_000_000),
                until: Date(timeIntervalSince1970: 1_700_003_600),
                maxRecords: 10
            )
        )
        report.string("pingCode",
                      expected: String(format: "0x%02x", simInt(dataset["pingCode"]) ?? 0),
                      actual: output["pingCode"] as? String)
        report.bool("available", expected: true, actual: output["available"] as? Bool)
        let synced = output["classes"] as? [String: Any] ?? [:]
        report.equal("classes.keys",
                     expected: ["emotion", "hrv", "skinTemperature", "sleepApnea"],
                     actual: Array(synced.keys).sorted())
        for name in ["skinTemperature", "hrv", "emotion", "sleepApnea"] {
            let entry = synced[name] as? [String: Any] ?? [:]
            report.expect(entry["skipped"] != nil, "classes.\(name).skipped",
                          "expected the capability gate to skip this class")
        }

        let sent = watch.requests(service: 0x34, command: 0x01)
        guard let pingRequest = sent.first else {
            report.fail("request.ping", expected: "one 34/01 ping", actual: "none")
            XCTFail("\n" + report.verdict())
            return
        }
        let ping = try P2PPacket(pingRequest.payload)
        report.int("request.ping.command", expected: 0x01, actual: Int(ping.command))
        report.int("request.ping.sequence", expected: 1, actual: Int(ping.sequence))
        report.string("request.ping.source", expected: "com.huawei.health", actual: ping.source)
        report.string("request.ping.destination", expected: "hw.watch.health.filesync", actual: ping.destination)
        report.note("the export encodes the P2P sequence as four bytes (00000001); docs/data/p2p.md and Gadgetbridge P2P.P2PCommand use a short, and the reader sends two bytes. The reader still decodes the four-byte reply.")

        XCTAssertTrue(report.problems.isEmpty, "\n" + report.verdict())
    }

    private func requestedServices(in payload: Data) throws -> [UInt8] {
        try HuaweiTLV.parse(payload).allValues(for: 0x81).compactMap { value in
            try HuaweiTLV.parse(value).firstValue(for: 0x02)?.first
        }
    }

    /// Flattens a `01/03` request into `[service, command…]` pairs, independent of how many
    /// `0x81` containers the payload uses.
    private func commandRequests(in payload: Data) throws -> [[Int]] {
        var pairs: [[Int]] = []
        for container in try HuaweiTLV.parse(payload).allValues(for: 0x81) {
            var service: Int?
            for field in try HuaweiTLV.parse(container).values {
                switch field.tag {
                case 0x02:
                    service = field.value.first.map(Int.init)
                case 0x03:
                    guard let current = service else { continue }
                    pairs.append([current] + field.value.map { Int($0) })
                    service = nil
                default:
                    continue
                }
            }
        }
        return pairs
    }
}

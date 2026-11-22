import Foundation
import XCTest
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

/// Replies in plaintext TLV; the data channel accepts plaintext replies for encrypted requests.
private final class CannedWatch: HuaweiByteTransport {
    private var incoming: [Data] = []
    private(set) var sent: [(service: UInt8, command: UInt8, payload: Data)] = []
    var respond: ((UInt8, UInt8, Data) throws -> [HuaweiMessage])?
    var onSend: ((UInt8, UInt8, Data) -> [HuaweiMessage])?
    var isClosed = false

    func enqueue(_ messages: [HuaweiMessage]) {
        for message in messages {
            let frames = try? HuaweiFrameEncoder.encode(
                serviceID: message.serviceID,
                commandID: message.commandID,
                payload: message.payload
            )
            incoming.append(contentsOf: frames ?? [])
        }
    }

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        let array = [UInt8](bytes)
        // Small test requests are single frames: 5a len(2) 00 service command payload crc(2)
        guard array.count >= 8, array[3] == 0x00 else { throw HuaweiCommandSessionError.emptyRead }
        let service = array[4]
        let command = array[5]
        let payload = Data(array[6..<(array.count - 2)])
        sent.append((service, command, payload))
        if let onSend { enqueue(onSend(service, command, payload)) }
        if let respond, command != 0x04, command != 0x06 { enqueue(try respond(service, command, payload)) }
    }

    func read(until deadline: TimeInterval) throws -> Data? {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard !incoming.isEmpty else { return nil }
        return incoming.removeFirst()
    }

    func close() { isClosed = true }
}

private func message(_ service: UInt8, _ command: UInt8, _ tlv: Data) -> HuaweiMessage {
    HuaweiMessage(serviceID: service, commandID: command, payload: tlv, wireData: Data())
}

private func makeChannel(_ watch: CannedWatch) throws -> HuaweiDataChannel {
    let wire = HuaweiCommandSession(transport: watch, clock: FixedClock(), timeout: 5)
    return try HuaweiDataChannel(
        wire: wire,
        key: Data(repeating: 0x11, count: 16),
        encryptionMethod: 0x00,
        supportType: 0x04,
        requestTimeout: 2
    )
}

private struct FixedClock: HuaweiClock {
    var now: TimeInterval { 0 }
}

final class DataReaderTests: XCTestCase {
    func testStepSampleBitmapDecodesOnlyPresentFields() {
        // bitmap1: steps + kcal + heart rate (single byte)
        var data = Data([0x02 | 0x04 | 0x40])
        data.append(contentsOf: [0x00, 0x64]) // steps 100
        data.append(contentsOf: [0x13, 0x88]) // 5000 millicalories = 5 kcal
        data.append(0x5a)                     // hr 90
        var sample: [String: Any] = ["t": 1]
        HuaweiActivityReader.decodeStepSample(data, into: &sample)
        XCTAssertEqual(sample["steps"] as? Int, 100)
        XCTAssertEqual(sample["kcal"] as? Double, 5)
        XCTAssertEqual(sample["kcalRaw"] as? Int, 5_000)
        XCTAssertEqual(sample["hr"] as? Int, 90)
        XCTAssertNil(sample["m"])
    }

    func testStepSampleSecondBitmapCarriesSpo2AndRestingHeartRate() {
        var data = Data([0x80, 0x03]) // second bitmap present: spo2 + rhr
        data.append(contentsOf: [0x61, 0x42]) // 97 %, 66 bpm
        var sample: [String: Any] = ["t": 1]
        HuaweiActivityReader.decodeStepSample(data, into: &sample)
        XCTAssertEqual(sample["spo2"] as? Int, 97)
        XCTAssertEqual(sample["rhr"] as? Int, 66)
    }

    func testSleepContainerDecodesPeriods() {
        let start: UInt32 = 1_700_000_000
        var raw = Data()
        for shift in stride(from: 24, through: 0, by: -8) { raw.append(UInt8((start >> shift) & 0xff)) }
        raw.append(contentsOf: [0x00, 0x5a]) // 90 minutes
        let container = try! HuaweiTLV.parse(HuaweiTLV.encode([
            (0x02, Data([0x00, 0x01])),
            (0x83, HuaweiTLV.encode([(0x04, Data([0x06])), (0x05, raw)])),
        ]))
        let periods = HuaweiActivityReader.parseSleepContainer(container)
        XCTAssertEqual(periods.count, 1)
        XCTAssertEqual(periods.first?["type"] as? String, "light")
        XCTAssertEqual(periods.first?["minutes"] as? Int, 90)
        XCTAssertEqual(periods.first?["start"] as? Int, Int(start))
        XCTAssertEqual(periods.first?["end"] as? Int, Int(start) + 90 * 60)
    }

    func testWorkoutTotalsComputeVO2MaxFromMaxMET() {
        let container = try! HuaweiTLV.parse(HuaweiTLV.encode([
            (0x02, Data([0x00, 0x07])),
            (0x04, Data([0x65, 0x00, 0x00, 0x00])),
            (0x05, Data([0x65, 0x00, 0x0e, 0x10])),
            (0x06, Data([0x00, 0x00, 0x01, 0x2c])),
            (0x0c, Data([0x5f, 0xb4])),
            (0x0e, Data([0x00, 0x00, 0x00, 0x23])),
            (0x10, Data([0x00, 0x01, 0x00, 0x00])),
            (0x14, Data([0x01])),
        ]))
        let totals = HuaweiWorkoutReader.parseTotals(container)
        XCTAssertEqual(totals["calories"] as? Int, 300)
        XCTAssertEqual(totals["minHeartRate"] as? Int, 95)
        XCTAssertEqual(totals["maxHeartRate"] as? Int, 180)
        XCTAssertEqual(totals["trainingEffectAerobic"] as? Double, 3.5)
        XCTAssertEqual(totals["typeName"] as? String, "running")
        // 65536 * 3.5 / 65536
        XCTAssertEqual(totals["vo2MaxMlKgMin"] as? Double, 3.5)
    }

    func testSequenceFileParsesSleepSummaryAndStages() throws {
        func big(_ value: Int, _ width: Int) -> Data {
            var bytes: [UInt8] = []
            for shift in stride(from: (width - 1) * 8, through: 0, by: -8) {
                bytes.append(UInt8((value >> shift) & 0xff))
            }
            return Data(bytes)
        }
        // 700013686 = fallAsleepTime, 700013245 = sleepScore
        let correctSummary = HuaweiTLV.encode([
            (0x81, HuaweiTLV.encode([
                (0x82, HuaweiTLV.encode([
                    (0x03, big(700013686, 4)), (0x04, Data([0x01])), (0x05, big(1_700_000_000, 4)),
                ])),
                (0x82, HuaweiTLV.encode([
                    (0x03, big(700013245, 4)), (0x04, Data([0x01])), (0x05, big(88, 4)),
                ])),
            ])),
        ])
        let values = try HuaweiFileParsers.sleepSummary(correctSummary)
        XCTAssertEqual(values["fallAsleepTime"] as? Int, 1_700_000_000)
        XCTAssertEqual(values["sleepScore"] as? Int, 88)

        // details: one 60-minute light record (duration 3600 LE, status 6)
        var details = big(3600, 4).reversedData + Data([0x06, 0x00, 0x00, 0x00])
        details.append(big(1800, 4).reversedData + Data([0x07, 0x00, 0x00, 0x00]))
        let stages = HuaweiFileParsers.sleepStages(details: details, start: 1_700_000_000)
        XCTAssertEqual(stages.count, 2)
        XCTAssertEqual(stages.first?["minutes"] as? Int, 60)
        XCTAssertEqual(stages.first?["status"] as? Int, 6)
        XCTAssertEqual(stages.last?["start"] as? Int, 1_700_003_600)

        // full file
        var file = Data()
        file.append(big(32 + 32 + correctSummary.count + details.count, 4))
        file.append(big(700013, 4))
        file.append(big(1, 2))
        file.append(big(1, 2))
        file.append(Data(repeating: 0, count: 20))
        file.append(big(1_700_000_000, 4))
        file.append(big(1_700_003_600, 4))
        file.append(Data([0x01, 0x02]))
        file.append(big(correctSummary.count, 2))
        file.append(big(details.count, 4))
        file.append(Data(repeating: 0, count: 16))
        file.append(correctSummary)
        file.append(details)
        let parsed = try HuaweiFileParsers.parseSequence(file)
        XCTAssertEqual(parsed.header.dictID, 700013)
        XCTAssertEqual(parsed.records.count, 1)
        XCTAssertEqual(try HuaweiFileParsers.sleepSummary(parsed.records[0].summary)["sleepScore"] as? Int, 88)
    }

    func testStressParserReadsVersion3Entries() {
        var file = Data(repeating: 0, count: 48)
        file[12] = 0x00
        file[13] = 0x03
        func be(_ value: Int, _ width: Int) -> Data {
            var bytes: [UInt8] = []
            for shift in stride(from: (width - 1) * 8, through: 0, by: -8) {
                bytes.append(UInt8((value >> shift) & 0xff))
            }
            return Data(bytes)
        }
        file.append(be(1_700_000_000, 4)) // start
        file.append(be(1_700_000_060, 4)) // end
        file.append(be(7, 4))              // algorithm
        file.append(contentsOf: [55, 2, 0, 0, 1, 1]) // score, level, flags
        for _ in 0..<12 { file.append(Data(repeating: 0, count: 4)) }
        let parsed = HuaweiFileParsers.parseStress(file)
        XCTAssertEqual(parsed["version"] as? Int, 3)
        let entries = parsed["entries"] as? [[String: Any]]
        XCTAssertEqual(entries?.count, 1)
        XCTAssertEqual(entries?.first?["score"] as? Int, 55)
        XCTAssertEqual(entries?.first?["level"] as? Int, 2)
    }

    func testGPSParserFollowsGadgetbridgeDeltas() {
        var file = Data(repeating: 0, count: 0x20)
        file.append(0x00) // fileType, no altitude
        var timestamp = UInt32(1_000).littleEndian
        withUnsafeBytes(of: &timestamp) { file.append(contentsOf: $0) }
        var lon = 13.0.bitPattern.littleEndian
        withUnsafeBytes(of: &lon) { file.append(contentsOf: $0) }
        var lat = 52.0.bitPattern.littleEndian
        withUnsafeBytes(of: &lat) { file.append(contentsOf: $0) }
        while file.count < 62 { file.append(0) }
        file.append(Data([0x01, 0x00])) // dt = 1 (little-endian)
        file.append(Data(repeating: 0, count: 2))
        var dLon = Float(0).bitPattern.littleEndian
        withUnsafeBytes(of: &dLon) { file.append(contentsOf: $0) }
        var dLat = Float(0).bitPattern.littleEndian
        withUnsafeBytes(of: &dLat) { file.append(contentsOf: $0) }
        file.append(Data(repeating: 0, count: 3)) // accuracy, velocity, pause
        let parsed = HuaweiFileParsers.parseGPS(file)
        let points = parsed["points"] as? [[String: Any]]
        XCTAssertEqual(points?.count, 1)
        XCTAssertEqual(points?.first?["t"] as? Int, 1_001)
        XCTAssertEqual((points?.first?["latitude"] as? Double) ?? 0, 52.0, accuracy: 0.0001)
        XCTAssertEqual((points?.first?["longitude"] as? Double) ?? 0, 13.0, accuracy: 0.0001)
    }

    func testFileDownloaderSendsBlocksAndCollectsPushes() throws {
        let watch = CannedWatch()
        let channel = try makeChannel(watch)
        watch.respond = { service, command, _ in
            guard service == 0x2c else { return [] }
            switch command {
            case 0x01:
                return [message(0x2c, 0x01, HuaweiTLV.encode([
                    (0x01, Data("rrisqi_data.bin".utf8)),
                    (0x02, Data([0x10])),
                    (0x03, Data([0x10])),
                    (0x04, Data([0x00, 0x00, 0x00, 0x06])),
                ]))]
            case 0x03:
                return [message(0x2c, 0x03, HuaweiTLV.encode([
                    (0x01, Data([0x10])),
                    (0x02, Data([0x02])),
                    (0x03, Data([0x00, 0x04])),
                    (0x04, Data([0x00, 0x00, 0x00, 0x06])),
                    (0x05, Data([0x01])),
                ]))]
            default:
                return []
            }
        }
        var pushedBlocks = 0
        watch.onSend = { service, command, payload in
            guard service == 0x2c, command == 0x04 else { return [] }
            let tlv = try? HuaweiTLV.parse(payload)
            let offset = tlv?.firstValue(for: 0x02).flatMap { value -> Int in
                var result = 0
                for byte in value { result = (result << 8) | Int(byte) }
                return result
            } ?? 0
            let chunk = pushedBlocks == 0 ? Data([0xaa, 0xbb, 0xcc]) : Data([0xdd, 0xee, 0xff])
            var body = Data([0x10])
            body.append(contentsOf: [0x00, 0x00, UInt8(offset >> 8), UInt8(offset & 0xff)])
            body.append(0x00)
            body.append(chunk)
            pushedBlocks += 1
            return [HuaweiMessage(serviceID: 0x2c, commandID: 0x05, payload: body, wireData: Data())]
        }
        let data = try HuaweiFileDownloader.download(
            using: channel, name: "rrisqi_data.bin", type: .rri,
            since: Date(timeIntervalSince1970: 1_700_000_000),
            until: Date(timeIntervalSince1970: 1_700_003_600)
        )
        XCTAssertEqual([UInt8](data), [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff])
        XCTAssertTrue(watch.sent.contains { $0.command == 0x06 })
    }
}

private extension Data {
    /// Little-endian bytes for the bytes already present (test helper).
    var reversedData: Data { Data(reversed()) }
}

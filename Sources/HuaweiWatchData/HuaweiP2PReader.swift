import Foundation
import HuaweiWatchCore

/// P2P data dictionary (`0x34`), mirroring `HuaweiP2PDataDictionarySyncService`: ping, then one
/// request per dictionary class; the watch answers with `cmd 2` data packets that must be
/// acknowledged with `cmd 3` (code `0xcf`). Classes are only requested when their expanded
/// capability bit is set.
public enum HuaweiP2PReader {
    public static let module = "hw.unitedevice.datadictionarysync"
    public static let package = "hw.watch.health.filesync"
    public static let fingerprint = "SystemApp"
    public static let localFingerprint = "UniteDeviceManagement"
    public static let pingPackage = "com.huawei.health"

    public struct DictionaryClass {
        public let id: Int
        public let name: String
        public let valueNames: [Int: String]
        public let capability: UInt16?
    }

    public static let classes: [DictionaryClass] = [
        DictionaryClass(id: 400012, name: "skinTemperature",
                        valueNames: [400012430: "temperatureCelsius"], capability: HuaweiExpandedCapability.temperature),
        DictionaryClass(id: 500044, name: "hrv",
                        valueNames: [500044831: "rmssdMilliseconds"], capability: HuaweiExpandedCapability.hrv),
        DictionaryClass(id: 500031, name: "emotion",
                        valueNames: [500031195: "status", 500031347: "valence",
                                     500031160: "originStatus", 500031842: "arousal"],
                        capability: HuaweiExpandedCapability.emotion),
        DictionaryClass(id: 500002, name: "sleepApnea",
                        valueNames: [500002847: "level"], capability: HuaweiExpandedCapability.sleepApnea),
    ]

    public static func read(
        using channel: HuaweiDataChannel,
        capabilities: HuaweiCapabilities,
        options: HuaweiFetchOptions
    ) throws -> [String: Any] {
        guard capabilities.supportsService(0x34) else { throw HuaweiDataError.unsupported("P2P service 0x34") }
        var sequence: UInt16 = 1

        func exchange(
            command: UInt8,
            source: String,
            destination: String,
            sourceFingerprint: String? = nil,
            destinationFingerprint: String? = nil,
            data: Data? = nil,
            code: Int? = nil,
            expectsData: Bool = false
        ) throws -> (code: Int, data: Data?) {
            var fields: [(tag: UInt8, value: Data)] = [
                (0x01, Data([command])),
                (0x02, HuaweiDataEncoding.bigEndian(sequence, width: 2)),
                (0x03, Data(source.utf8)),
                (0x04, Data(destination.utf8)),
            ]
            if command == 0x02 {
                fields.append((0x05, Data((sourceFingerprint ?? localFingerprint).utf8)))
                fields.append((0x06, Data((destinationFingerprint ?? fingerprint).utf8)))
            }
            if let data, !data.isEmpty { fields.append((0x07, data)) }
            if let code { fields.append((0x08, HuaweiDataEncoding.bigEndian(UInt32(code), width: 4))) }
            let sentSequence = sequence
            sequence &+= 1
            try channel.send(serviceID: 0x34, commandID: 0x01, payload: HuaweiTLV.encode(fields))

            let deadline = ProcessInfo.processInfo.systemUptime + 10
            var ackCode: Int?
            var ackDeadline: TimeInterval?
            while ProcessInfo.processInfo.systemUptime < deadline {
                if let ackDeadline, ProcessInfo.processInfo.systemUptime >= ackDeadline {
                    // The watch acknowledged but has no data for this class/window.
                    return (ackCode ?? 0, nil)
                }
                let remaining = deadline - ProcessInfo.processInfo.systemUptime
                let message = try channel.readMessage(timeout: remaining)
                guard message.serviceID == 0x34, message.commandID == 0x01 else { continue }
                guard let packet = try? P2PPacket(message.payload) else { continue }
                if HuaweiTrace.enabled {
                    fputs("[trace] p2p cmd=\(packet.command) seq=\(packet.sequence) expected=\(sentSequence) code=\(packet.code.map(String.init) ?? "-") data=\(packet.data?.count ?? 0)\n", stderr)
                }
                // The watch acknowledges a data request with cmd 3 and sends the payload as a
                // separate cmd 2 packet, so an ack alone is not the answer.
                if packet.command == 0x02, packet.sequence == sentSequence, let data = packet.data {
                    try acknowledge(channel: channel, packet: packet, sequence: &sequence)
                    return (packet.code ?? 0, data)
                }
                if packet.command == 0x03, packet.sequence == sentSequence, let data = packet.data {
                    return (packet.code ?? 0, data)
                }
                if packet.command == 0x03, packet.sequence == sentSequence {
                    if expectsData {
                        // Gadgetbridge treats the data command as fire-and-forget: the ack means
                        // "handled", and a payload (if any) follows as cmd 2. Give it 2 seconds.
                        ackCode = packet.code
                        ackDeadline = ProcessInfo.processInfo.systemUptime + 2
                        continue
                    }
                    return (packet.code ?? 0, nil)
                }
                // A watch-initiated ping or data packet must be acknowledged before reading on.
                if packet.command == 0x01 || packet.command == 0x02 {
                    try acknowledge(channel: channel, packet: packet, sequence: &sequence)
                }
            }
            throw HuaweiCommandSessionError.timeout
        }

        var result: [String: Any] = [:]
        let ping = try exchange(command: 0x01, source: pingPackage, destination: package)
        result["pingCode"] = String(format: "0x%02x", ping.code)
        guard (ping.code & 0xff) == 0xca else {
            result["available"] = false
            result["note"] = "the watch did not answer the P2P ping with 0xca"
            return result
        }
        result["available"] = true

        var synced: [String: Any] = [:]
        for dictionary in classes {
            if let capability = dictionary.capability, !capabilities.hasExpandedCapability(capability) {
                synced[dictionary.name] = ["skipped": "expanded capability \(capability) is not set"]
                continue
            }
            synced[dictionary.name] = sync(
                dictionary: dictionary, channel: channel, exchange: exchange,
                since: options.since, progress: options.progress
            )
        }
        result["classes"] = synced
        return result
    }

    static func acknowledge(channel: HuaweiDataChannel, packet: P2PPacket, sequence: inout UInt16) throws {
        let sent = sequence
        sequence &+= 1
        let payload = HuaweiTLV.encode([
            (0x01, Data([0x03])),
            (0x02, HuaweiDataEncoding.bigEndian(sent, width: 2)),
            (0x03, Data(packet.destination.utf8)),
            (0x04, Data(packet.source.utf8)),
            (0x08, HuaweiDataEncoding.bigEndian(UInt32(0xcf), width: 4)),
        ])
        try channel.send(serviceID: 0x34, commandID: 0x01, payload: payload)
    }

    static func sync(
        dictionary: DictionaryClass,
        channel: HuaweiDataChannel,
        exchange: (UInt8, String, String, String?, String?, Data?, Int?, Bool) throws -> (code: Int, data: Data?),
        since: Date,
        progress: (String) -> Void
    ) -> [String: Any] {
        var start = Int(since.timeIntervalSince1970 * 1000)
        var values: [[String: Any]] = []
        var pages = 0
        var lastTimestamp = 0
        while pages < 20 {
            pages += 1
            progress("P2P \(dictionary.name) page \(pages)")
            let inner: [(tag: UInt8, value: Data)] = [
                (0x01, Data([0x01])),
                (0x02, minimalBytes(dictionary.id)),
                (0x05, HuaweiDataEncoding.bigEndian(UInt64(start), width: 8)),
                (0x06, HuaweiDataEncoding.bigEndian(UInt64(Date().timeIntervalSince1970 * 1000), width: 8)),
                (0x0d, Data([0x01])),
            ]
            var data = Data([0x01])
            data.append(HuaweiTLV.encode(inner))
            guard let response = try? exchange(0x02, module, package, nil, nil, data, nil, true) else {
                return ["class": dictionary.id, "valueCount": 0, "values": [],
                        "empty": true, "note": "the watch did not acknowledge this class"]
            }
            guard let body = response.data else {
                return ["class": dictionary.id, "valueCount": values.count, "values": values,
                        "pages": pages, "empty": true]
            }
            guard body.first == 0x01 else {
                return ["error": "unsupported P2P payload", "values": values]
            }
            let tlv: HuaweiTLV
            do {
                tlv = try HuaweiTLV.parse(Data(body.dropFirst()))
            } catch {
                return ["error": "malformed P2P response", "values": values]
            }
            if let operation = tlv.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.int), operation != 1 {
                return ["error": "unsupported P2P operation \(operation)", "values": values]
            }
            var received = 0
            for block in tlv.allValues(for: 0x83) {
                guard let blockTLV = try? HuaweiTLV.parse(block) else { continue }
                for record in blockTLV.allValues(for: 0x84) {
                    guard let recordTLV = try? HuaweiTLV.parse(record) else { continue }
                    guard let startValue = recordTLV.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.int) else { continue }
                    let endValue = recordTLV.firstValue(for: 0x06).flatMap(HuaweiDataEncoding.int) ?? 0
                    let modify = recordTLV.firstValue(for: 0x0c).flatMap(HuaweiDataEncoding.int) ?? 0
                    var entry: [String: Any] = [
                        "start": startValue, "startISO": HuaweiDataEncoding.iso(startValue / 1000),
                    ]
                    if endValue > 0 { entry["end"] = endValue; entry["endISO"] = HuaweiDataEncoding.iso(endValue / 1000) }
                    if modify > 0 { entry["modify"] = modify }
                    var decoded: [[String: Any]] = []
                    for container in recordTLV.allValues(for: 0x87) {
                        guard let containerTLV = try? HuaweiTLV.parse(container) else { continue }
                        for valueBox in containerTLV.allValues(for: 0x88) {
                            guard let box = try? HuaweiTLV.parse(valueBox),
                                  let type = box.firstValue(for: 0x09).flatMap(HuaweiDataEncoding.int) else { continue }
                            var value: [String: Any] = [
                                "id": type,
                                "name": dictionary.valueNames[type] ?? "unknown(\(type))",
                            ]
                            if let raw = box.firstValue(for: 0x0a), let number = HuaweiDataEncoding.double(raw) {
                                value["value"] = number
                            } else if let raw = box.firstValue(for: 0x0b), let text = HuaweiDataEncoding.string(raw) {
                                value["string"] = text
                            }
                            decoded.append(value)
                        }
                    }
                    entry["values"] = decoded
                    values.append(entry)
                    received += 1
                    lastTimestamp = max(lastTimestamp, max(endValue, modify))
                }
            }
            if received == 0 { break }
            start = lastTimestamp + 1_000
        }
        return ["class": dictionary.id, "valueCount": values.count, "values": values, "pages": pages]
    }

    static func minimalBytes(_ value: Int) -> Data {
        var bytes: [UInt8] = []
        var remaining = value
        while remaining > 0 {
            bytes.insert(UInt8(remaining & 0xff), at: 0)
            remaining >>= 8
        }
        return Data(bytes.isEmpty ? [0] : bytes)
    }
}

/// Minimal P2P frame (`P2P.java`): tags 01 cmd, 02 sequence, 03/04 packages, 05/06 fingerprints,
/// 07 data, 08 code.
struct P2PPacket {
    let command: UInt8
    let sequence: UInt16
    let source: String
    let destination: String
    let data: Data?
    let code: Int?

    init(_ payload: Data) throws {
        let tlv = try HuaweiTLV.parse(payload)
        guard let command = tlv.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.int),
              let sequence = tlv.firstValue(for: 0x02).flatMap(HuaweiDataEncoding.int),
              let source = tlv.firstValue(for: 0x03).flatMap(HuaweiDataEncoding.string),
              let destination = tlv.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.string) else {
            throw HuaweiDataError.malformed("P2P packet is missing its header")
        }
        self.command = UInt8(truncatingIfNeeded: command)
        self.sequence = UInt16(truncatingIfNeeded: sequence)
        self.source = source
        self.destination = destination
        self.data = tlv.firstValue(for: 0x07)
        self.code = tlv.firstValue(for: 0x08).flatMap(HuaweiDataEncoding.int)
    }
}

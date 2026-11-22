import Foundation
import HuaweiWatchCore

/// File types used by both download services (`FileDownloadService2C.FileType`).
public enum HuaweiFileType: UInt8 {
    case sleepState = 0x0e
    case sleepData = 0x0f
    case rri = 0x10
    case gps = 0x11
    case pdr = 0x12
    case sequenceData = 0x16
    case ecg = 0x18
}

public enum HuaweiFileDownloadError: Error, LocalizedError, Equatable {
    case invalidSize(Int)
    case noData
    case incomplete(expected: Int, received: Int)
    case fileMismatch

    public var errorDescription: String? {
        switch self {
        case .invalidSize(let size): return "The watch reported an invalid file size (\(size))."
        case .noData: return "The watch reported an empty file."
        case .incomplete(let expected, let received):
            return "The file transfer stopped early (\(received) of \(expected) bytes)."
        case .fileMismatch: return "The watch sent data for a different file id."
        }
    }
}

/// New-sync (`0x2C`) file download, matching `HuaweiFileDownloadManager`:
/// init `2C/01` → info `2C/03` → `2C/04` block requests answered by a burst of `2C/05` pushes
/// → complete `2C/06`. The download is strictly sequential; `send` is used for the block request
/// because the watch does not answer it directly.
public enum HuaweiFileDownloader {
    public static func download(
        using channel: HuaweiDataChannel,
        name: String,
        type: HuaweiFileType,
        since: Date,
        until: Date,
        dictID: Int = 0
    ) throws -> Data {
        var initFields: [(tag: UInt8, value: Data)] = [
            (0x01, Data(name.utf8)),
            (0x02, Data([type.rawValue])),
            (0x05, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(since), width: 4)),
            (0x06, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(until), width: 4)),
        ]
        if dictID > 0 && type == .sequenceData {
            initFields.append((0x0c, HuaweiDataEncoding.bigEndian(UInt32(dictID), width: 4)))
        }
        let initResponse = try channel.request(
            serviceID: 0x2c,
            commandID: 0x01,
            payload: HuaweiTLV.encode(initFields),
            timeout: 12
        )
        let initTLV = try HuaweiTLV.parse(initResponse.payload)
        guard let fileId = initTLV.firstValue(for: 0x03).flatMap(HuaweiDataEncoding.int) else {
            throw HuaweiDataError.malformed("2C/01 response has no file id")
        }
        guard let size = initTLV.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int) else {
            throw HuaweiDataError.malformed("2C/01 response has no file size")
        }
        if size <= 0 { throw HuaweiFileDownloadError.noData }

        let infoResponse = try channel.request(
            serviceID: 0x2c,
            commandID: 0x03,
            payload: HuaweiTLV.encode([
                (0x01, Data([UInt8(fileId)])),
                (0x02, Data()), (0x03, Data()), (0x04, Data()), (0x05, Data()),
            ]),
            timeout: 12
        )
        let info = try HuaweiTLV.parse(infoResponse.payload)
        let timeout = max(Double(info.firstValue(for: 0x02).flatMap(HuaweiDataEncoding.int) ?? 5), 3)
        let maxBlockSize = info.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int) ?? 4096
        let noEncrypt = info.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.bool) ?? false
        guard maxBlockSize > 0 else { throw HuaweiDataError.malformed("2C/03 reported a zero block size") }
        if HuaweiTrace.enabled {
            fputs("[trace] 2c file=\(name) id=\(fileId) size=\(size) block=\(maxBlockSize) timeout=\(timeout) noEncrypt=\(noEncrypt)\n", stderr)
        }

        var data = Data()
        var blocks = 0
        while data.count < size {
            blocks += 1
            guard blocks <= 10_000 else { throw HuaweiFileDownloadError.incomplete(expected: size, received: data.count) }
            let want = min(maxBlockSize, size - data.count)
            var blockFields: [(tag: UInt8, value: Data)] = [
                (0x01, Data([UInt8(fileId)])),
                (0x02, HuaweiDataEncoding.bigEndian(UInt32(data.count), width: 4)),
                (0x03, HuaweiDataEncoding.bigEndian(UInt32(want), width: 4)),
            ]
            // sequence_data block requests carry the dictionary id as well (Gadgetbridge's
            // RequestBlock does this only for file id 0x16).
            if dictID > 0 && type == .sequenceData {
                blockFields.append((0x04, HuaweiDataEncoding.bigEndian(UInt32(dictID), width: 4)))
            }
            try channel.send(
                serviceID: 0x2c,
                commandID: 0x04,
                payload: HuaweiTLV.encode(blockFields),
                encrypted: !noEncrypt
            )
            let blockDeadline = ProcessInfo.processInfo.systemUptime + timeout
            var blockBytes = 0
            while blockBytes < want {
                let remaining = blockDeadline - ProcessInfo.processInfo.systemUptime
                guard remaining > 0 else { break }
                guard let message = try? channel.readMessage(timeout: remaining) else { break }
                guard message.serviceID == 0x2c, message.commandID == 0x05 else { continue }
                let payload = message.payload
                guard payload.count >= 6 else { throw HuaweiDataError.malformed("2C/05 block is too short") }
                guard let chunkFileID = HuaweiDataEncoding.int(payload.prefix(1)) else {
                    throw HuaweiDataError.malformed("2C/05 block has no file id")
                }
                guard chunkFileID == fileId else { throw HuaweiFileDownloadError.fileMismatch }
                let chunk = payload.dropFirst(6)
                let allowed = min(chunk.count, want - blockBytes)
                data.append(chunk.prefix(allowed))
                blockBytes += allowed
                // Every push refreshes the inactivity timeout in Gadgetbridge.
            }
            if HuaweiTrace.enabled {
                fputs("[trace] 2c block offset=\(data.count) got=\(blockBytes) want=\(want)\n", stderr)
            }
            if blockBytes == 0 { break }
        }

        guard data.count == size else {
            throw HuaweiFileDownloadError.incomplete(expected: size, received: data.count)
        }
        try channel.send(
            serviceID: 0x2c,
            commandID: 0x06,
            payload: HuaweiTLV.encode([
                (0x01, Data([UInt8(fileId)])),
                (0x02, Data([0x01])),
            ])
        )
        return data
    }

    /// Old-sync (`0x0A`) download: init returns a `;`-separated file list, then per file
    /// params → info → blocks → complete. Used when the watch reports the old sync mode.
    public static func downloadLegacy(
        using channel: HuaweiDataChannel,
        type: HuaweiFileType,
        since: Date,
        until: Date,
        fileKind: UInt8
    ) throws -> [(name: String, data: Data)] {
        var initFields: [(tag: UInt8, value: Data)]
        switch type {
        case .sleepState, .sleepData:
            initFields = [
                (0x02, Data([0x01])),
                (0x83, HuaweiTLV.encode([
                    (0x04, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(since), width: 4)),
                    (0x05, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(until), width: 4)),
                ])),
            ]
        case .rri:
            initFields = [
                (0x02, Data([0x04])),
                (0x8f, HuaweiTLV.encode([
                    (0x10, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(since), width: 4)),
                    (0x11, HuaweiDataEncoding.bigEndian(HuaweiDataEncoding.epoch(until), width: 4)),
                ])),
            ]
        default:
            throw HuaweiDataError.unsupported("legacy download for file type \(type)")
        }
        let initResponse = try channel.request(
            serviceID: 0x0a, commandID: 0x01, payload: HuaweiTLV.encode(initFields), timeout: 12
        )
        let initTLV = try HuaweiTLV.parse(initResponse.payload)
        let names = (initTLV.firstValue(for: 0x01).flatMap(HuaweiDataEncoding.string) ?? "")
            .split(separator: ";").map(String.init).filter { !$0.isEmpty }
        guard !names.isEmpty else { return [] }

        let paramsResponse = try channel.request(
            serviceID: 0x0a,
            commandID: 0x02,
            payload: HuaweiTLV.encode([(0x06, Data([fileKind]))])
        )
        let params = try HuaweiTLV.parse(paramsResponse.payload)
        let maxBlockSize = params.firstValue(for: 0x04).flatMap(HuaweiDataEncoding.int) ?? 4096
        let timeout = max(Double(params.firstValue(for: 0x05).flatMap(HuaweiDataEncoding.int) ?? 5), 3)

        var files: [(String, Data)] = []
        for name in names {
            let infoResponse = try channel.request(
                serviceID: 0x0a,
                commandID: 0x03,
                payload: HuaweiTLV.encode([(0x01, Data(name.utf8))])
            )
            let info = try HuaweiTLV.parse(infoResponse.payload)
            let size = info.firstValue(for: 0x02).flatMap(HuaweiDataEncoding.int) ?? 0
            guard size > 0 else { files.append((name, Data())); continue }
            var data = Data()
            // The first 0A/05 packet number is accepted as-is (some firmware starts at 1); later
            // packets must follow consecutively, which still detects duplicates and reordering.
            var expectedPacket: Int?
            while data.count < size {
                let want = min(maxBlockSize, size - data.count)
                try channel.send(
                    serviceID: 0x0a,
                    commandID: 0x04,
                    payload: HuaweiTLV.encode([
                        (0x01, Data(name.utf8)),
                        (0x02, HuaweiDataEncoding.bigEndian(UInt32(data.count), width: 4)),
                        (0x03, HuaweiDataEncoding.bigEndian(UInt32(want), width: 4)),
                    ])
                )
                let blockDeadline = ProcessInfo.processInfo.systemUptime + timeout
                var blockBytes = 0
                while blockBytes < want {
                    let remaining = blockDeadline - ProcessInfo.processInfo.systemUptime
                    guard remaining > 0 else { break }
                    guard let message = try? channel.readMessage(timeout: remaining) else { break }
                    guard message.serviceID == 0x0a, message.commandID == 0x05 else { continue }
                    guard !message.payload.isEmpty else { continue }
                    let packet = Int(message.payload[0])
                    if let expectedPacket {
                        guard packet == expectedPacket else { throw HuaweiFileDownloadError.fileMismatch }
                    }
                    expectedPacket = packet + 1
                    let chunk = message.payload.dropFirst()
                    let allowed = min(chunk.count, want - blockBytes)
                    data.append(chunk.prefix(allowed))
                    blockBytes += allowed
                }
                if HuaweiTrace.enabled {
                fputs("[trace] 2c block offset=\(data.count) got=\(blockBytes) want=\(want)\n", stderr)
            }
            if blockBytes == 0 { break }
            }
            if data.count == size {
                try channel.send(
                    serviceID: 0x0a,
                    commandID: 0x06,
                    payload: HuaweiTLV.encode([(0x06, Data([0x01]))])
                )
            }
            files.append((name, data))
        }
        return files
    }
}

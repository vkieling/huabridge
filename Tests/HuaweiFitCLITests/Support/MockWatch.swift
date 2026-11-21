import CryptoKit
import Foundation
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT
@testable import HuaweiFitCLI

final class ManualHuaweiClock: HuaweiClock {
    private(set) var now: TimeInterval = 0

    func advance(to time: TimeInterval) {
        now = max(now, time)
    }
}

enum MockWatchError: Error, Equatable {
    case commandOutOfOrder
    case forbiddenCommand(service: UInt8, command: UInt8)
    case malformedRequest
    case invalidClientProof
}

final class MockHuaweiWatch {
    private enum State {
        case awaitingLinkParameters
        case awaitingDeviceStatus
        case awaitingAuthentication
        case awaitingBondParameters
        case awaitingBond
        case authenticated
    }

    private let serverNonce: Data
    private let authVersion: UInt8
    private let supportType: UInt8?
    private let sendInvalidProof: Bool
    private let responseSliceSize: Int
    private let unexpectedResponseCommand: UInt8?
    private let expectDeviceStatus: Bool
    private let expectBondAfterAuthentication: Bool
    private let bondParametersStatus: UInt8
    private var state = State.awaitingLinkParameters
    private(set) var receivedCommands: [(service: UInt8, command: UInt8)] = []
    private(set) var authenticated = false

    init(
        serverNonce: Data = Data(0..<16),
        authVersion: UInt8 = 0x01,
        supportType: UInt8? = 0x00,
        sendInvalidProof: Bool = false,
        responseSliceSize: Int = 244,
        unexpectedResponseCommand: UInt8? = nil,
        expectDeviceStatus: Bool = false,
        expectBondAfterAuthentication: Bool = false,
        bondParametersStatus: UInt8 = 0x00
    ) {
        self.serverNonce = serverNonce
        self.authVersion = authVersion
        self.supportType = supportType
        self.sendInvalidProof = sendInvalidProof
        self.responseSliceSize = responseSliceSize
        self.unexpectedResponseCommand = unexpectedResponseCommand
        self.expectDeviceStatus = expectDeviceStatus
        self.expectBondAfterAuthentication = expectBondAfterAuthentication
        self.bondParametersStatus = bondParametersStatus
    }

    func receive(_ message: HuaweiMessage) throws -> Data {
        receivedCommands.append((message.serviceID, message.commandID))
        guard message.serviceID == 0x01 else {
            throw MockWatchError.forbiddenCommand(service: message.serviceID, command: message.commandID)
        }
        switch (message.commandID, state) {
        case (0x01, .awaitingLinkParameters):
            try validateLinkParametersRequest(message.payload)
            state = expectDeviceStatus ? .awaitingDeviceStatus : .awaitingAuthentication
            var fields: [(tag: UInt8, value: Data)] = [
                (0x01, Data([0x02])),
                (0x02, Data([0x00, 0xf4])),
                (0x03, Data([0x00, 0x14])),
                (0x04, Data([0x00, 0x00])),
                (0x05, Data([0x00, authVersion]) + serverNonce),
                (0x08, Data([0x00])),
                (0x09, Data([0x00])),
                (0x0c, Data([0x00])),
            ]
            if let supportType { fields.append((0x07, Data([supportType]))) }
            fields.sort { $0.tag < $1.tag }
            let response = HuaweiTLV.encode(fields)
            var responseBytes = try responseFrame(commandID: 0x01, payload: response)
            if let unexpectedResponseCommand {
                responseBytes.append(try responseFrame(commandID: unexpectedResponseCommand, payload: Data()))
            }
            return responseBytes

        case (0x16, .awaitingDeviceStatus):
            let request = try HuaweiTLV.parse(message.payload)
            guard request.values.map(\.tag) == [0x01], request.values[0].value.isEmpty else {
                throw MockWatchError.malformedRequest
            }
            state = .awaitingAuthentication
            return try responseFrame(commandID: 0x16, payload: HuaweiTLV.encode([(0x01, Data([0x00]))]))

        case (0x13, .awaitingAuthentication):
            let tlv = try HuaweiTLV.parse(message.payload)
            guard tlv.values.map(\.tag) == [0x01, 0x02],
                  let challenge = tlv.firstValue(for: 0x01),
                  let nonceField = tlv.firstValue(for: 0x02),
                  nonceField.count == 18,
                  nonceField[0] == 0x00,
                  nonceField[1] == authVersion else {
                throw MockWatchError.malformedRequest
            }
            let doubleNonce = serverNonce + Data(nonceField.dropFirst(2))
            guard challenge == digest(message: Data([0x01, 0x00]), nonce: doubleNonce) else {
                throw MockWatchError.invalidClientProof
            }
            state = .authenticated
            var responseProof = digest(message: Data([0x01, 0x10]), nonce: doubleNonce)
            if sendInvalidProof { responseProof[responseProof.startIndex] ^= 0xff }
            state = expectBondAfterAuthentication ? .awaitingBondParameters : .authenticated
            authenticated = !expectBondAfterAuthentication
            return try responseFrame(commandID: 0x13, payload: HuaweiTLV.encode([(0x01, responseProof)]))

        case (0x0f, .awaitingBondParameters):
            let request = try HuaweiTLV.parse(message.payload)
            guard request.firstValue(for: 0x03)?.count == 6,
                  request.firstValue(for: 0x04) == Data([0x02]),
                  request.firstValue(for: 0x07)?.count == 17 else {
                throw MockWatchError.malformedRequest
            }
            state = .awaitingBond
            let counter = Data([0x00, 0x00, 0x00, 0x07])
            return try responseFrame(commandID: 0x0f, payload: HuaweiTLV.encode([
                (0x01, Data([bondParametersStatus])),
                (0x09, counter),
            ]))

        case (0x0e, .awaitingBond):
            let request = try HuaweiTLV.parse(message.payload)
            guard request.firstValue(for: 0x03) == Data([0x00]),
                  request.firstValue(for: 0x05)?.count == 6,
                  let encryptedCredential = request.firstValue(for: 0x06), !encryptedCredential.isEmpty,
                  request.firstValue(for: 0x07)?.count == 16 else {
                throw MockWatchError.malformedRequest
            }
            state = .authenticated
            authenticated = true
            return try responseFrame(commandID: 0x0e, payload: Data())

        case (_, .authenticated):
            throw MockWatchError.forbiddenCommand(service: message.serviceID, command: message.commandID)

        default:
            throw MockWatchError.commandOutOfOrder
        }
    }

    private func validateLinkParametersRequest(_ payload: Data) throws {
        let tlv = try HuaweiTLV.parse(payload)
        guard tlv.values.map(\.tag) == [0x01, 0x02, 0x03, 0x04],
              tlv.values.allSatisfy({ $0.value.isEmpty }) else {
            throw MockWatchError.malformedRequest
        }
    }

    private func responseFrame(commandID: UInt8, payload: Data) throws -> Data {
        try HuaweiFrameEncoder.encode(
            serviceID: 0x01,
            commandID: commandID,
            payload: payload,
            sliceSize: responseSliceSize
        ).reduce(into: Data()) {
            $0.append($1)
        }
    }

    /// Separate peer-side implementation; intentionally does not call HuaweiLegacyAuthentication.
    private func digest(message: Data, nonce: Data) -> Data {
        let secret = Data([
            0x70, 0xfb, 0x6c, 0x24, 0x03, 0x5f, 0xdb, 0x55,
            0x2f, 0x38, 0x89, 0x8a, 0xee, 0xde, 0x3f, 0x69,
        ])
        let inner = hmac(key: secret + message, data: nonce)
        return hmac(key: inner, data: nonce)
    }

    private func hmac(key: Data, data: Data) -> Data {
        Data(HMAC<SHA256>.authenticationCode(for: data, using: SymmetricKey(data: key)))
    }
}

final class InMemoryHuaweiTransport: HuaweiByteTransport {
    private struct ScheduledChunk {
        let time: TimeInterval
        let bytes: Data
    }

    private let peer: MockHuaweiWatch
    private let clock: ManualHuaweiClock
    private let chunkPattern: [Int]
    private let responseDelay: TimeInterval
    private let chunkInterval: TimeInterval
    private let writeDelay: TimeInterval
    private let duplicateResponses: Bool
    private var requestDecoder = HuaweiFrameDecoder()
    private var incoming: [ScheduledChunk] = []
    private var chunkIndex = 0
    private(set) var writes: [Data] = []
    private(set) var isClosed = false

    init(
        peer: MockHuaweiWatch,
        clock: ManualHuaweiClock,
        chunkPattern: [Int] = [Int.max],
        responseDelay: TimeInterval = 0,
        chunkInterval: TimeInterval = 0,
        writeDelay: TimeInterval = 0,
        duplicateResponses: Bool = false
    ) {
        self.peer = peer
        self.clock = clock
        self.chunkPattern = chunkPattern.isEmpty ? [Int.max] : chunkPattern
        self.responseDelay = responseDelay
        self.chunkInterval = chunkInterval
        self.writeDelay = writeDelay
        self.duplicateResponses = duplicateResponses
    }

    func write(_ bytes: Data, until deadline: TimeInterval) throws {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        clock.advance(to: clock.now + writeDelay)
        guard clock.now < deadline else { throw HuaweiCommandSessionError.timeout }
        writes.append(bytes)
        let messages = try requestDecoder.append(bytes)
        for message in messages {
            let response = try peer.receive(message)
            if duplicateResponses {
                var duplicated = response
                duplicated.append(response)
                enqueue(duplicated)
            } else {
                enqueue(response)
            }
        }
    }

    func read(until deadline: TimeInterval) throws -> Data? {
        guard !isClosed else { throw HuaweiCommandSessionError.closed }
        guard let next = incoming.first, next.time <= deadline else {
            clock.advance(to: deadline)
            return nil
        }
        incoming.removeFirst()
        clock.advance(to: next.time)
        return next.bytes
    }

    func close() {
        isClosed = true
    }

    private func enqueue(_ bytes: Data) {
        var offset = 0
        var chunkNumber = 0
        let start = clock.now + responseDelay
        while offset < bytes.count {
            let requestedSize = chunkPattern[chunkIndex % chunkPattern.count]
            let count = max(1, min(requestedSize, bytes.count - offset))
            let chunk = Data(bytes[offset..<(offset + count)])
            incoming.append(ScheduledChunk(time: start + Double(chunkNumber) * chunkInterval, bytes: chunk))
            offset += count
            chunkIndex += 1
            chunkNumber += 1
        }
    }
}

final class InMemoryHuaweiCredentialStore: HuaweiCredentialStore {
    private var values: [String: Data] = [:]

    func read(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws -> Data? {
        values[key(slot, deviceAddress)]
    }

    func write(_ value: Data, to slot: HuaweiCredentialSlot, deviceAddress: String?) throws {
        values[key(slot, deviceAddress)] = value
    }

    func delete(_ slot: HuaweiCredentialSlot, deviceAddress: String?) throws {
        values.removeValue(forKey: key(slot, deviceAddress))
    }

    private func key(_ slot: HuaweiCredentialSlot, _ deviceAddress: String?) -> String {
        "\(slot.rawValue):\(deviceAddress ?? "global")"
    }
}

import Foundation

public enum HuaweiAuthenticationExchangeError: Error, LocalizedError, Equatable {
    case ambiguousDeviceStatus(UInt8)
    case malformedPacket(String)
    case invalidBondCredential
    case unsupportedBondingStatus(UInt8)

    public var errorDescription: String? {
        switch self {
        case .ambiguousDeviceStatus(let status):
            return String(format: "Huawei DeviceStatus returned unrecognized value 0x%02x.", status)
        case .malformedPacket(let reason): return "Malformed Huawei authentication exchange: \(reason)"
        case .invalidBondCredential: return "The Huawei credential or first-session key has an invalid length."
        case .unsupportedBondingStatus(let status):
            return String(format: "Huawei BondParams returned an unrecognized status 0x%02x.", status)
        }
    }
}

public enum HuaweiDeviceStatusAssessment: Equatable {
    /// Gadgetbridge treats a missing status TLV as -1 and continues authentication.
    case notReported
    /// Only the known Gadgetbridge continuation values 0 and 1 are accepted. Their semantics are
    /// deliberately not inferred here.
    case reported(UInt8)
}

public struct HuaweiBondParameters: Equatable {
    public let status: UInt8
    public let encryptionCounter: UInt32

    /// Gadgetbridge skips this bond request for status 1 except in HiChain Lite mode.
    public func requiresBondRequest(isHiChainLite: Bool) -> Bool {
        isHiChainLite || status != 0x01
    }
}

/// Exact request/response codecs for the unauthenticated DeviceStatus, PIN, and bonding exchanges.
/// They do not themselves open a connection or decide whether the selected device branch is safe.
public enum HuaweiAuthenticationExchanges {
    public static let serviceID: UInt8 = 0x01
    public static let deviceStatusCommandID: UInt8 = 0x16
    public static let pinCodeCommandID: UInt8 = 0x2c
    public static let bondCommandID: UInt8 = 0x0e
    public static let bondParametersCommandID: UInt8 = 0x0f

    public static func deviceStatusRequestPayload() -> Data {
        HuaweiTLV.encodeEmptyTags([0x01])
    }

    public static func parseDeviceStatus(_ payload: Data) throws -> HuaweiDeviceStatusAssessment {
        let tlv: HuaweiTLV
        do {
            tlv = try HuaweiTLV.parse(payload)
        } catch {
            throw HuaweiAuthenticationExchangeError.malformedPacket(error.localizedDescription)
        }
        guard let statusData = try uniqueValue(0x01, in: tlv) else {
            return .notReported
        }
        guard statusData.count == 1 else {
            throw HuaweiAuthenticationExchangeError.malformedPacket("DeviceStatus tag 0x01 must be one byte")
        }
        guard statusData[0] == 0x00 || statusData[0] == 0x01 else {
            throw HuaweiAuthenticationExchangeError.ambiguousDeviceStatus(statusData[0])
        }
        return .reported(statusData[0])
    }

    public static func pinCodeRequestPayload() -> Data {
        HuaweiTLV.encodeEmptyTags([0x01])
    }

    public static func parsePinCode(_ payload: Data, authVersion: UInt8, encryptionMethod: UInt8) throws -> Data {
        let tlv: HuaweiTLV
        do {
            tlv = try HuaweiTLV.parse(payload)
        } catch {
            throw HuaweiAuthenticationExchangeError.malformedPacket(error.localizedDescription)
        }
        guard let ciphertext = try uniqueValue(0x01, in: tlv),
              let iv = try uniqueValue(0x02, in: tlv) else {
            throw HuaweiAuthenticationExchangeError.malformedPacket("PIN response requires one ciphertext and one IV")
        }
        do {
            return try HuaweiTransactionCrypto.decryptPIN(
                ciphertext: ciphertext,
                iv: iv,
                authVersion: authVersion,
                method: encryptionMethod
            )
        } catch {
            throw HuaweiAuthenticationExchangeError.malformedPacket("PIN decryption failed")
        }
    }

    public static func bondParametersRequestPayload(identity: HuaweiClientIdentity) throws -> Data {
        try identity.validate()
        return HuaweiTLV.encode([
            (0x01, Data()),
            (0x03, identity.bondSerial),
            (0x04, Data([0x02])),
            (0x05, Data()),
            (0x07, identity.bondAddress),
            (0x09, Data()),
        ])
    }

    public static func parseBondParameters(_ payload: Data) throws -> HuaweiBondParameters {
        let tlv: HuaweiTLV
        do {
            tlv = try HuaweiTLV.parse(payload)
        } catch {
            throw HuaweiAuthenticationExchangeError.malformedPacket(error.localizedDescription)
        }
        guard let statusData = try uniqueValue(0x01, in: tlv),
              let counterData = try uniqueValue(0x09, in: tlv) else {
            throw HuaweiAuthenticationExchangeError.malformedPacket("BondParams response requires status and encryption counter")
        }
        guard statusData.count == 1 else {
            throw HuaweiAuthenticationExchangeError.malformedPacket("BondParams status must be one byte")
        }
        guard counterData.count == 4 else {
            throw HuaweiAuthenticationExchangeError.malformedPacket("BondParams encryption counter must be four bytes")
        }
        let status = statusData[0]
        guard status == 0x00 || status == 0x01 else {
            throw HuaweiAuthenticationExchangeError.unsupportedBondingStatus(status)
        }
        let counter = counterData.reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
        return HuaweiBondParameters(status: status, encryptionCounter: counter)
    }

    public static func bondRequestPayload(
        identity: HuaweiClientIdentity,
        credential: Data,
        authenticationMode: UInt8,
        authVersion: UInt8,
        firstKey: Data,
        encryptionMethod: UInt8,
        deviceBluetoothAddress: String,
        iv: Data
    ) throws -> Data {
        try identity.validate()
        guard credential.count == 16, firstKey.count == 16 else {
            throw HuaweiAuthenticationExchangeError.invalidBondCredential
        }

        let encryptionKey: Data
        if authenticationMode == 0x02 {
            encryptionKey = firstKey
        } else {
            encryptionKey = try HuaweiTransactionCrypto.deriveBondEncryptionKey(
                authVersion: authVersion,
                bluetoothAddress: deviceBluetoothAddress
            )
        }
        let encryptedCredential = try HuaweiTransactionCrypto.encrypt(
            credential,
            key: encryptionKey,
            method: encryptionMethod,
            iv: iv
        )
        return HuaweiTLV.encode([
            (0x01, Data()),
            (0x03, Data([0x00])),
            (0x05, identity.bondSerial),
            (0x06, encryptedCredential),
            (0x07, iv),
        ])
    }

    public static func parseBondResponse(_ payload: Data) throws {
        do {
            _ = try HuaweiTLV.parse(payload)
        } catch {
            throw HuaweiAuthenticationExchangeError.malformedPacket(error.localizedDescription)
        }
    }

    private static func uniqueValue(_ tag: UInt8, in tlv: HuaweiTLV) throws -> Data? {
        let values = tlv.allValues(for: tag)
        guard values.count <= 1 else {
            throw HuaweiAuthenticationExchangeError.malformedPacket(String(format: "tag 0x%02x is duplicated", tag))
        }
        return values.first
    }
}

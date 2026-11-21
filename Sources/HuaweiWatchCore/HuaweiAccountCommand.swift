import Foundation

public enum HuaweiAccountCommandError: Error, LocalizedError, Equatable {
    case invalidAccountID
    case unsupportedCapabilities

    public var errorDescription: String? {
        switch self {
        case .invalidAccountID: return "Huawei account ID must contain 1–64 ASCII decimal digits."
        case .unsupportedCapabilities: return "The watch has not advertised both required account-pairing commands."
        }
    }
}

public struct HuaweiAccountCapabilities: Equatable {
    public let supportedServices: Set<UInt8>
    public let supportedCommandsByService: [UInt8: Set<UInt8>]
    public let expandedCapabilityIDs: Set<UInt16>

    private var accountCommands: Set<UInt8> { supportedCommandsByService[HuaweiAccountCommand.serviceID] ?? [] }
    public var supportsAccountJudgment: Bool { supportedServices.contains(HuaweiAccountCommand.serviceID) && accountCommands.contains(0x05) }
    public var supportsAccountSwitch: Bool { supportedServices.contains(HuaweiAccountCommand.serviceID) && accountCommands.contains(0x06) }
    public var supportsDiffAccountPairingOptimization: Bool { expandedCapabilityIDs.contains(0x00ac) }
    public var supportsSameAccountPairing: Bool { supportsAccountJudgment && supportsAccountSwitch }
}

public enum HuaweiAccountResponseAssessment: Equatable {
    /// Gadgetbridge currently accepts the packet without parsing any result/status field.
    /// Receipt alone must therefore not be presented as accepted account identity.
    case receivedButUnclassified
}

public enum HuaweiAccountCommand {
    public static let serviceID: UInt8 = 0x1a
    public static let commandID: UInt8 = 0x05

    public static func requestPayload(accountID: String, capabilities: HuaweiAccountCapabilities) throws -> Data {
        guard HuaweiAccountID.isValid(accountID) else { throw HuaweiAccountCommandError.invalidAccountID }
        guard capabilities.supportsSameAccountPairing else { throw HuaweiAccountCommandError.unsupportedCapabilities }

        var fields: [(tag: UInt8, value: Data)] = [(0x01, HuaweiTLV.encodeString(accountID))]
        if capabilities.supportsDiffAccountPairingOptimization {
            fields.append((0x03, Data([0x01])))
        }
        return HuaweiTLV.encode(fields)
    }

    public static func assessResponse(_ payload: Data) throws -> HuaweiAccountResponseAssessment {
        _ = try HuaweiTLV.parse(payload)
        return .receivedButUnclassified
    }
}

public enum HuaweiAccountID {
    /// This is an input-sanity bound, not a Huawei protocol length requirement. The ID stays a
    /// decimal string throughout storage and packet encoding; in particular, it is never truncated.
    public static let maximumLength = 64

    public static func isValid(_ value: String) -> Bool {
        let bytes = Array(value.utf8)
        return !bytes.isEmpty
            && bytes.count <= maximumLength
            && bytes.allSatisfy { (0x30...0x39).contains($0) }
    }

    public static func masked(_ value: String) -> String {
        guard isValid(value) else { return "not configured" }
        let visibleDigits = value.utf8.count > 4 ? 4 : 0
        let maskedDigits = value.utf8.count - visibleDigits
        let suffix = visibleDigits == 0 ? "" : String(value.suffix(visibleDigits))
        return String(repeating: "•", count: maskedDigits) + suffix
    }
}

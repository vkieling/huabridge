import Foundation

public enum HuaweiCapabilityError: Error, LocalizedError, Equatable {
    case missingServiceList
    case malformedServiceList
    case serviceNotAdvertised(UInt8)
    case malformedCommandList(String)
    case commandListMissingService(UInt8)
    case expandedCapabilitiesUnavailable
    case malformedExpandedCapabilities

    public var errorDescription: String? {
        switch self {
        case .missingServiceList: return "The watch did not return its supported-service list."
        case .malformedServiceList: return "The watch returned an invalid supported-service list."
        case .serviceNotAdvertised(let service):
            return String(format: "The watch did not advertise Huawei service 0x%02x.", service)
        case .malformedCommandList(let reason): return "Malformed Huawei supported-commands response: \(reason)"
        case .commandListMissingService(let service):
            return String(format: "No command advertisement was returned for service 0x%02x.", service)
        case .expandedCapabilitiesUnavailable: return "The watch did not return expanded Huawei capabilities."
        case .malformedExpandedCapabilities: return "The watch returned malformed expanded Huawei capabilities."
        }
    }
}

public struct HuaweiDiscoveredCapabilities: Equatable {
    public let accountCapabilities: HuaweiAccountCapabilities
    public let supportsExpandedCapabilities: Bool
}

/// Read-only capability request/response codecs for the subset required by same-account pairing.
/// The service and command order matches Gadgetbridge's DeviceConfig capability tables.
public enum HuaweiCapabilityDiscovery {
    public static let supportedServicesCommand: UInt8 = 0x02
    public static let supportedCommandsCommand: UInt8 = 0x03
    public static let expandCapabilitiesCommand: UInt8 = 0x37

    public static let knownServices: [UInt8] = [
        0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a,
        0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14,
        0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1d, 0x20,
        0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2a, 0x2b, 0x2d, 0x2e,
        0x30, 0x32, 0x33, 0x34, 0x35,
    ]

    public static let knownCommandsByService: [UInt8: [UInt8]] = [
        0x01: [0x04, 0x07, 0x08, 0x09, 0x0a, 0x0d, 0x0e, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1b, 0x1a, 0x1d, 0x21, 0x22, 0x23, 0x24, 0x29, 0x2a, 0x2b, 0x32, 0x2e, 0x31, 0x30, 0x35, 0x36, 0x37, 0x2f],
        0x1a: [0x01, 0x03, 0x07, 0x05, 0x06],
    ]

    public static func supportedServicesRequestPayload() -> Data {
        HuaweiTLV.encode([(0x01, Data(knownServices))])
    }

    public static func parseSupportedServices(_ payload: Data) throws -> Set<UInt8> {
        let tlv = try HuaweiTLV.parse(payload)
        let values = tlv.allValues(for: 0x02)
        guard values.count == 1, let bitmap = values.first else {
            throw HuaweiCapabilityError.missingServiceList
        }
        guard bitmap.count == knownServices.count, bitmap.allSatisfy({ $0 == 0 || $0 == 1 }) else {
            throw HuaweiCapabilityError.malformedServiceList
        }
        var supported: Set<UInt8> = [0x01] // Gadgetbridge treats DeviceConfig as always present.
        for (service, flag) in zip(knownServices, bitmap) where flag == 1 {
            supported.insert(service)
        }
        return supported
    }

    public static func supportedCommandsRequestPayload(for services: [UInt8]) throws -> Data {
        guard !services.isEmpty else {
            throw HuaweiCapabilityError.malformedCommandList("no services were requested")
        }
        var entries: [(tag: UInt8, value: Data)] = []
        for service in services {
            guard let commands = knownCommandsByService[service] else {
                throw HuaweiCapabilityError.malformedCommandList(String(format: "unknown requested service 0x%02x", service))
            }
            entries.append((0x02, Data([service])))
            entries.append((0x03, Data(commands)))
        }
        return HuaweiTLV.encode([(0x81, HuaweiTLV.encode(entries))])
    }

    public static func parseSupportedCommands(_ payload: Data, requestedServices: [UInt8], strict: Bool = true) throws -> [UInt8: Set<UInt8>] {
        let outer = try HuaweiTLV.parse(payload)
        let containers = outer.allValues(for: 0x81)
        guard containers.count == 1, let container = containers.first else {
            throw HuaweiCapabilityError.malformedCommandList("missing or duplicate 0x81 container")
        }
        let items = try HuaweiTLV.parse(container)
        var result: [UInt8: Set<UInt8>] = [:]
        var pendingService: UInt8?

        for item in items.values {
            switch item.tag {
            case 0x02:
                guard item.value.count == 1, pendingService == nil else {
                    throw HuaweiCapabilityError.malformedCommandList("invalid or repeated service entry")
                }
                pendingService = item.value[0]
            case 0x04:
                guard let service = pendingService,
                      let knownCommands = knownCommandsByService[service],
                      item.value.count == knownCommands.count,
                      item.value.allSatisfy({ $0 == 0 || $0 == 1 }) else {
                    throw HuaweiCapabilityError.malformedCommandList("invalid command bitmap")
                }
                guard result[service] == nil else {
                    throw HuaweiCapabilityError.malformedCommandList("duplicate service command bitmap")
                }
                result[service] = Set(zip(knownCommands, item.value).compactMap { pair in
                    pair.1 == 1 ? pair.0 : nil
                })
                pendingService = nil
            default:
                throw HuaweiCapabilityError.malformedCommandList(String(format: "unexpected nested tag 0x%02x", item.tag))
            }
        }
        guard pendingService == nil else {
            throw HuaweiCapabilityError.malformedCommandList("service entry has no command bitmap")
        }
        if strict {
            for service in requestedServices where result[service] == nil {
                throw HuaweiCapabilityError.commandListMissingService(service)
            }
        }
        return result
    }

    public static func expandCapabilitiesRequestPayload() -> Data {
        HuaweiTLV.encodeEmptyTags([0x01])
    }

    public static func parseExpandedCapabilities(_ payload: Data) throws -> Set<UInt16> {
        let tlv = try HuaweiTLV.parse(payload)
        let values = tlv.allValues(for: 0x01)
        guard values.count == 1, let bitmap = values.first, !bitmap.isEmpty else {
            throw HuaweiCapabilityError.expandedCapabilitiesUnavailable
        }
        guard bitmap.count <= 8192 else { throw HuaweiCapabilityError.malformedExpandedCapabilities }
        var result: Set<UInt16> = []
        for (byteIndex, byte) in bitmap.enumerated() {
            for bit in 0..<8 where byte & (1 << bit) != 0 {
                result.insert(UInt16(byteIndex * 8 + bit))
            }
        }
        return result
    }

    public static func discover(
        servicePayload: Data,
        commandPayload: Data,
        expandedPayload: Data?
    ) throws -> HuaweiDiscoveredCapabilities {
        let services = try parseSupportedServices(servicePayload)
        guard services.contains(HuaweiAccountCommand.serviceID) else {
            throw HuaweiCapabilityError.serviceNotAdvertised(HuaweiAccountCommand.serviceID)
        }
        let commands = try parseSupportedCommands(commandPayload, requestedServices: [0x01, HuaweiAccountCommand.serviceID])
        let expanded = try expandedPayload.map(parseExpandedCapabilities) ?? []
        return HuaweiDiscoveredCapabilities(
            accountCapabilities: HuaweiAccountCapabilities(
                supportedServices: services,
                supportedCommandsByService: commands,
                expandedCapabilityIDs: expanded
            ),
            supportsExpandedCapabilities: commands[0x01]?.contains(expandCapabilitiesCommand) == true
        )
    }
}

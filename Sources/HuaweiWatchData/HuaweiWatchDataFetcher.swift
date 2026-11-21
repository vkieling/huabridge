import Foundation
import HuaweiWatchCore

/// Data areas that `huawei-fit fetch` can read. Every reader is read-only; the only writes are
/// protocol acknowledgements required by the watch.
public enum HuaweiDataArea: String, CaseIterable {
    case capabilities
    case device
    case activity
    case sleep
    case workouts
    case alarms
    case watchfaces
    case apps
    case music
    case contacts
    case files
    case p2p
    case all

    public var readers: [HuaweiDataArea] {
        self == .all ? HuaweiDataArea.allCases.filter { $0 != .all && $0 != .capabilities } : [self]
    }
}

public struct HuaweiFetchOptions {
    public var since: Date
    public var until: Date
    public var maxRecords: Int
    public var includeWorkoutSamples: Bool
    public var includeECGSamples: Bool
    /// When set, raw downloaded files are written here (verbatim watch data).
    public var rawDirectory: URL?
    public var progress: (String) -> Void

    public init(
        since: Date,
        until: Date,
        maxRecords: Int = 2_000,
        includeWorkoutSamples: Bool = true,
        includeECGSamples: Bool = false,
        rawDirectory: URL? = nil,
        progress: @escaping (String) -> Void = { _ in }
    ) {
        self.since = since
        self.until = until
        self.maxRecords = maxRecords
        self.includeWorkoutSamples = includeWorkoutSamples
        self.includeECGSamples = includeECGSamples
        self.rawDirectory = rawDirectory
        self.progress = progress
    }
}

public enum HuaweiWatchDataFetcher {
    /// Runs the requested areas in a fixed order and returns them keyed by area name. A failing
    /// area is reported with `error` instead of aborting the rest.
    public static func fetch(
        areas: [HuaweiDataArea],
        channel: HuaweiDataChannel,
        capabilities: HuaweiCapabilities,
        options: HuaweiFetchOptions
    ) -> [String: Any] {
        var output: [String: Any] = [:]
        for area in areas {
            options.progress("reading \(area.rawValue)")
            do {
                output[area.rawValue] = try read(
                    area: area, channel: channel, capabilities: capabilities, options: options
                )
            } catch {
                output[area.rawValue] = ["error": error.localizedDescription]
            }
        }
        return output
    }

    static func read(
        area: HuaweiDataArea,
        channel: HuaweiDataChannel,
        capabilities: HuaweiCapabilities,
        options: HuaweiFetchOptions
    ) throws -> [String: Any] {
        switch area {
        case .capabilities:
            return try describe(capabilities)
        case .device:
            return HuaweiDeviceReader.read(using: channel, capabilities: capabilities)
        case .activity:
            return try HuaweiActivityReader.read(using: channel, options: options)
        case .sleep:
            return try HuaweiActivityReader.readSleep(using: channel, options: options)
        case .workouts:
            return try HuaweiWorkoutReader.read(using: channel, capabilities: capabilities, options: options)
        case .alarms:
            return try HuaweiAlarmReader.read(using: channel, capabilities: capabilities)
        case .watchfaces:
            return try HuaweiWatchfaceReader.read(using: channel)
        case .apps:
            return try HuaweiAppReader.read(using: channel)
        case .music:
            return try HuaweiMusicReader.read(using: channel)
        case .contacts:
            return try HuaweiContactsReader.read(using: channel, capabilities: capabilities)
        case .files:
            return try HuaweiFileReader.read(using: channel, capabilities: capabilities, options: options)
        case .p2p:
            return try HuaweiP2PReader.read(using: channel, capabilities: capabilities, options: options)
        case .all:
            throw HuaweiDataError.unsupported("area all")
        }
    }

    /// Machine-readable capability summary, also used by `fetch capabilities`.
    public static func describe(_ capabilities: HuaweiCapabilities) throws -> [String: Any] {
        let services = capabilities.supportedServices.sorted().map { service -> [String: Any] in
            let commands = (capabilities.supportedCommandsByService[service] ?? []).sorted()
            return [
                "id": String(format: "0x%02x", service),
                "name": HuaweiCapabilityTable.serviceNames[service] ?? "unknown",
                "commands": commands.map { String(format: "0x%02x", $0) },
            ]
        }
        var areas: [String: Any] = [:]
        for area in HuaweiDataArea.allCases where area != .all {
            if area == .capabilities { continue }
            areas[area.rawValue] = availability(area, capabilities)
        }
        var expanded: [String: Any] = [:]
        let interesting: [String: UInt16] = [
            "dualSocket": HuaweiExpandedCapability.dualSocket,
            "temperature": HuaweiExpandedCapability.temperature,
            "ecg": HuaweiExpandedCapability.ecg,
            "sleepApnea": HuaweiExpandedCapability.sleepApnea,
            "dictSleepSync": HuaweiExpandedCapability.dictSleepSync,
            "bedTime": HuaweiExpandedCapability.bedTime,
            "emotion": HuaweiExpandedCapability.emotion,
            "hrv": HuaweiExpandedCapability.hrv,
        ]
        for (name, bit) in interesting.sorted(by: { $0.value < $1.value }) {
            expanded[name] = capabilities.hasExpandedCapability(bit)
        }
        expanded["arrhythmia"] = HuaweiExpandedCapability.arrhythmia.allSatisfy { capabilities.hasExpandedCapability($0) }
        return [
            "services": services,
            "expandedCapabilityCount": capabilities.expandedCapabilityIDs.count,
            "expandedCapabilities": expanded,
            "areas": areas,
        ]
    }

    /// Why an area is (un)available, based on the advertised services/commands.
    public static func availability(_ area: HuaweiDataArea, _ capabilities: HuaweiCapabilities) -> [String: Any] {
        func result(_ supported: Bool, _ reason: String) -> [String: Any] {
            ["supported": supported, "reason": reason]
        }
        switch area {
        case .capabilities:
            return result(true, "always")
        case .device:
            return result(capabilities.supportsService(0x01), "service 0x01")
        case .activity, .sleep:
            return result(capabilities.supportsService(0x07), "service 0x07")
        case .workouts:
            return result(capabilities.supportsService(0x17), "service 0x17")
        case .alarms:
            return result(capabilities.supportsService(0x08), "service 0x08")
        case .watchfaces:
            return result(capabilities.supportsService(0x27) || capabilities.supportsService(0x0f), "service 0x27/0x0f")
        case .apps:
            return result(capabilities.supportsService(0x2a) || capabilities.supportsService(0x0d), "service 0x2a/0x0d")
        case .music:
            return result(capabilities.supportsService(0x25) || capabilities.supportsService(0x10), "service 0x25/0x10")
        case .contacts:
            return result(capabilities.supportsService(0x03), "service 0x03")
        case .files:
            return result(true, "0x2C is probed; settings decide old/new sync")
        case .p2p:
            return result(capabilities.supportsService(0x34), "service 0x34")
        case .all:
            return result(false, "aggregate")
        }
    }
}

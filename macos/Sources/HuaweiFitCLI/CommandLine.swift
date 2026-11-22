import Foundation
import IOBluetooth
import Darwin
import HuaweiWatchCore
import HuaweiWatchData
import HuaweiWatchMacBT

private struct Options {
    let command: String
    var deviceAddress: String?
    var timeout: TimeInterval = 12
    var capturePath: String?
    var json = false
    var verbose = false
    var confirmPair = false
    var area: String?
    var since: String?
    var until: String?
    var outDirectory = "samples"
    var maxRecords = 2_000
    var workoutSamples = true
    var ecgSamples = false
}

enum CLI {
    static func run(arguments: [String]) throws {
        if arguments.first == "account" {
            try runAccount(arguments: Array(arguments.dropFirst()))
            return
        }
        if arguments.first == "credentials" {
            try runCredentials(arguments: Array(arguments.dropFirst()))
            return
        }

        let options = try parse(arguments)

        switch options.command {
        case "doctor":
            let status = BluetoothClient.controllerStatus()
            let result: [String: Any] = [
                "platform": "macOS",
                "bluetoothControllerAvailable": status.available,
                "bluetoothPowerState": status.state,
                "huaweiServiceUUID": BluetoothClient.huaweiServiceUUID,
                "authenticationAttempted": false,
                "healthDataAccessed": false,
            ]
            emit(result, json: options.json) {
                print("Platform: macOS")
                print("Bluetooth controller: \(status.available ? "available" : "unavailable")")
                print("Bluetooth power: \(status.state)")
                print("Huawei RFCOMM service UUID: \(BluetoothClient.huaweiServiceUUID)")
                print("This command does not connect to or modify the watch.")
            }

        case "devices":
            let devices = BluetoothClient.listPairedDevices()
            let result: [String: Any] = ["devices": devices.map(\.json)]
            emit(result, json: options.json) {
                if devices.isEmpty {
                    print("No Bluetooth devices are paired with this Mac.")
                } else {
                    for device in devices {
                        print("\(device.name)  \(device.address)  paired=\(device.paired)")
                    }
                }
            }

        case "scan":
            let scan = try BluetoothClient.scan(timeout: options.timeout)
            let devices = scan.devices
            let result: [String: Any] = ["devices": devices.map(\.json), "scanTimedOut": scan.timedOut]
            emit(result, json: options.json) {
                if devices.isEmpty {
                    print("No devices found. A failed inquiry does not prove RFCOMM is unavailable.")
                } else {
                    for device in devices {
                        print("\(device.name)  \(device.address)  paired=\(device.paired)")
                    }
                }
            }

        case "pair":
            let address = try requiredAddress(options)
            guard options.confirmPair else {
                throw CLIError.usage("pair can change the watch's trust state; re-run with --confirm-same-account-pair")
            }
            let accountID = try HuaweiAccountSource.resolve().accountID
            fputs("Same-account pairing with \(HuaweiAccountID.masked(accountID)). Accept a pairing confirmation on the watch if shown; DECLINE any reset/restore prompt. No retries.\n", stderr)
            let result = try PairingClient.pairSameAccount(
                address: address, timeout: options.timeout, accountID: accountID
            ) { stage in fputs("… \(stage)\n", stderr) }
            emit(result, json: true) {}

        case "fetch":
            guard let areaName = options.area, let area = HuaweiDataArea(rawValue: areaName) else {
                throw CLIError.usage("fetch requires an area: \(HuaweiDataArea.allCases.map(\.rawValue).joined(separator: ", "))")
            }
            let address = try requiredAddress(options)
            let accountID = try HuaweiAccountSource.resolve().accountID
            let now = Date()
            let until = try parseDate(options.until) ?? now
            let since = try parseDate(options.since) ?? until.addingTimeInterval(-7 * 24 * 60 * 60)
            guard since < until else { throw CLIError.usage("--since must be before --until") }

            let runDirectory = try SampleStore(root: options.outDirectory).makeRunDirectory()
            var output: [String: Any] = [:]
            // The watch starts rejecting commands after a long single session (observed as
            // 0x000186A4), so each area gets its own authenticated connection. A short pause lets
            // the watch release the previous RFCOMM link.
            for (position, requestedArea) in area.readers.enumerated() {
                if position > 0 { Thread.sleep(forTimeInterval: 1.5) }
                fputs("… connecting for \(requestedArea.rawValue)\n", stderr)
                do {
                    let connection = try WatchConnection.open(
                        address: address, timeout: options.timeout, accountID: accountID, allowBind: false
                    ) { stage in fputs("… \(stage)\n", stderr) }
                    defer { connection.close() }
                    let fetchOptions = HuaweiFetchOptions(
                        since: since,
                        until: until,
                        maxRecords: options.maxRecords,
                        includeWorkoutSamples: options.workoutSamples,
                        includeECGSamples: options.ecgSamples,
                        rawDirectory: runDirectory.appendingPathComponent("raw"),
                        progress: { stage in fputs("… \(stage)\n", stderr) }
                    )
                    let result = HuaweiWatchDataFetcher.fetch(
                        areas: [requestedArea], channel: connection.channel,
                        capabilities: connection.capabilities, options: fetchOptions
                    )
                    output.merge(result) { _, new in new }
                } catch {
                    output[requestedArea.rawValue] = ["error": error.localizedDescription]
                }
            }
            output["meta"] = [
                "device": deviceName(address: address),
                "intent": "reconnect",
                "since": ISO8601DateFormatter().string(from: since),
                "until": ISO8601DateFormatter().string(from: until),
                "sampleDirectory": runDirectory.path,
                "connectionsPerArea": true,
            ]
            try SampleStore.write(output, to: runDirectory)
            if options.json {
                emit(output, json: true) {}
            } else {
                print("Stored samples in \(runDirectory.path)")
                print(SampleStore.summary(output))
            }

        case "diagnose":
            let address = try requiredAddress(options)
            var result = BluetoothClient.diagnose(address: address)
            result["credentialState"] = credentialState(address: address)
            result["credentialFile"] = FileHuaweiCredentialStore.defaultURL.path
            emit(result, json: true) {}

        case "services":
            let address = try requiredAddress(options)
            if options.verbose { fputs("Querying Huawei's SDP service UUID for \(address)…\n", stderr) }
            let (device, channelID) = try BluetoothClient.queryService(address: address, timeout: options.timeout)
            let result: [String: Any] = [
                "device": device.nameOrAddress ?? "Unknown device",
                "address": BluetoothClient.canonicalAddress(device),
                "serviceUUID": BluetoothClient.huaweiServiceUUID,
                "found": true,
                "rfcommChannel": Int(channelID),
                "authenticated": false,
            ]
            emit(result, json: options.json) {
                print("Device: \(device.nameOrAddress ?? "Unknown device") (\(BluetoothClient.canonicalAddress(device)))")
                print("Huawei service: found (\(BluetoothClient.huaweiServiceUUID))")
                print("RFCOMM channel: \(channelID)")
                print("No RFCOMM data channel was opened; authentication was not attempted.")
            }

        case "probe":
            let address = try requiredAddress(options)
            fputs("Safety: this sends one unencrypted link-parameters query only. No authentication, pairing API, reset, or sync command is used. macOS/watch may still request Bluetooth pairing as part of opening RFCOMM; cancel that prompt if it appears.\n", stderr)
            if options.verbose { fputs("Connecting to \(address)…\n", stderr) }
            let result = try BluetoothClient.probe(address: address, timeout: options.timeout, capturePath: options.capturePath)
            emit(result, json: options.json) {
                print("Device: \(result["device"] ?? "unknown") (\(result["address"] ?? "unknown"))")
                print("Huawei service: found")
                print("Link-parameters response: valid; CRC passed; \(result["responseBytes"] ?? 0) bytes")
                if let parameters = result["parameters"] as? [String: Any], !parameters.isEmpty {
                    for key in parameters.keys.sorted() {
                        print("\(key): \(parameters[key]!)")
                    }
                } else {
                    print("No recognized link-parameter TLVs were returned.")
                }
                print("Authenticated: no")
                print("Health data synced: no")
                if let capturePath = result["capturePath"] { print("Raw response capture: \(capturePath)") }
                print("Disconnected.")
            }

        case "help", "--help", "-h":
            printUsage()

        default:
            throw CLIError.usage("Unknown command: \(options.command)")
        }
    }

    /// Keychain-only check that the stored credential belongs to the current HUAWEI_USER_ID.
    private static func credentialState(address: String) -> String {
        guard let accountID = try? HuaweiAccountSource.resolve().accountID else { return "accountIDNotConfigured" }
        let lifecycle = HuaweiCredentialLifecycle(store: FileHuaweiCredentialStore())
        let device = address.replacingOccurrences(of: "-", with: ":").uppercased()
        do {
            if try lifecycle.verifiedCredential(accountID: accountID, deviceAddress: device) != nil { return "verified" }
            if try lifecycle.pendingCredential(accountID: accountID, deviceAddress: device) != nil { return "pending" }
            return "none"
        } catch HuaweiCredentialLifecycleError.accountMismatch {
            return "accountMismatch"
        } catch {
            return "error: \(error.localizedDescription)"
        }
    }

    /// Keychain is only used by `credentials migrate`; every live command uses the 0600 file store.
    private static func runCredentials(arguments: [String]) throws {
        guard let subcommand = arguments.first, ["status", "migrate"].contains(subcommand) else {
            throw CLIError.usage("credentials requires status or migrate")
        }
        let flags = Array(arguments.dropFirst())
        var device: String?
        var json = false
        var index = 0
        while index < flags.count {
            switch flags[index] {
            case "--json": json = true
            case "--device":
                index += 1
                guard index < flags.count else { throw CLIError.usage("--device requires an address") }
                device = flags[index]
            default: throw CLIError.usage("Unknown credentials option: \(flags[index])")
            }
            index += 1
        }
        let store = FileHuaweiCredentialStore()
        switch subcommand {
        case "status":
            let address = device?.replacingOccurrences(of: "-", with: ":").uppercased()
            let slots = try store.presentSlots(deviceAddress: address)
            emit(["path": store.url.path, "slots": slots, "usesKeychain": false], json: json) {
                print("Credential file: \(store.url.path)")
                print(slots.isEmpty ? "Stored slots: none" : "Stored slots: \(slots.joined(separator: ", "))")
            }
        case "migrate":
            guard let device else { throw CLIError.usage("credentials migrate requires --device") }
            let address = device.replacingOccurrences(of: "-", with: ":").uppercased()
            let result = try HuaweiCredentialMigration.migrate(
                deviceAddress: address,
                from: KeychainHuaweiCredentialStore(),
                to: store
            )
            switch result {
            case .migrated(let slots):
                emit(["path": store.url.path, "migrated": slots, "nowUsesKeychain": false], json: json) {
                    print("Moved \(slots.joined(separator: ", ")) from Keychain to \(store.url.path)")
                }
            case .nothingToMigrate:
                emit(["path": store.url.path, "migrated": [String](), "nowUsesKeychain": false], json: json) {
                    print("No Keychain records found to migrate; using \(store.url.path)")
                }
            }
        default:
            break
        }
    }

    private static func runAccount(arguments: [String]) throws {
        guard arguments.first == "status" else {
            throw CLIError.usage("account supports only status; set HUAWEI_USER_ID in .env to configure the ID")
        }
        var json = false
        for flag in arguments.dropFirst() {
            guard flag == "--json" else { throw CLIError.usage("Unknown account option: \(flag)") }
            json = true
        }
        do {
            let resolved = try HuaweiAccountSource.resolve()
            let masked = HuaweiAccountID.masked(resolved.accountID)
            emit(["configured": true, "maskedAccountID": masked, "source": resolved.source], json: json) {
                print("Huawei account ID: \(masked) (from \(resolved.source))")
            }
        } catch HuaweiAccountSourceError.notConfigured {
            emit(["configured": false], json: json) {
                print("Huawei account ID: not configured (set HUAWEI_USER_ID in .env)")
            }
        }
    }

    static func printFailure(_ error: Error, arguments: [String]) {
        let json = arguments.contains("--json")
        if json, let data = try? JSONSerialization.data(withJSONObject: ["error": error.localizedDescription], options: [.prettyPrinted, .sortedKeys]),
           let output = String(data: data, encoding: .utf8) {
            print(output)
        } else {
            fputs("Error: \(error.localizedDescription)\n", stderr)
            if error is CLIError { printUsage(to: stderr) }
        }
    }

    private static func parse(_ arguments: [String]) throws -> Options {
        guard let command = arguments.first else { throw CLIError.usage("Missing command") }
        var options = Options(command: command)
        var index = 1

        while index < arguments.count {
            let argument = arguments[index]
            switch argument {
            case "--json": options.json = true
            case "--verbose": options.verbose = true
            case "--confirm-same-account-pair": options.confirmPair = true
            case "--device":
                index += 1
                guard index < arguments.count else { throw CLIError.usage("--device requires an address") }
                options.deviceAddress = arguments[index]
            case "--timeout":
                index += 1
                guard index < arguments.count, let timeout = Double(arguments[index]), timeout > 0, timeout <= 120 else {
                    throw CLIError.usage("--timeout requires a number greater than 0 and at most 120 seconds")
                }
                options.timeout = timeout
            case "--since":
                index += 1
                guard index < arguments.count, !arguments[index].isEmpty else { throw CLIError.usage("--since requires a date or day offset") }
                options.since = arguments[index]
            case "--until":
                index += 1
                guard index < arguments.count, !arguments[index].isEmpty else { throw CLIError.usage("--until requires a date or day offset") }
                options.until = arguments[index]
            case "--out":
                index += 1
                guard index < arguments.count, !arguments[index].isEmpty else { throw CLIError.usage("--out requires a directory") }
                options.outDirectory = arguments[index]
            case "--max-records":
                index += 1
                guard index < arguments.count, let count = Int(arguments[index]), count > 0, count <= 100_000 else {
                    throw CLIError.usage("--max-records requires a positive integer (at most 100000)")
                }
                options.maxRecords = count
            case "--no-workout-samples": options.workoutSamples = false
            case "--ecg-samples": options.ecgSamples = true
            case "--capture":
                index += 1
                guard index < arguments.count, !arguments[index].isEmpty else { throw CLIError.usage("--capture requires a file path") }
                options.capturePath = arguments[index]
            default:
                if !argument.hasPrefix("-"), options.area == nil, options.command == "fetch" {
                    options.area = argument
                } else {
                    throw CLIError.usage("Unknown option: \(argument)")
                }
            }
            index += 1
        }

        if options.capturePath != nil && command != "probe" {
            throw CLIError.usage("--capture is supported only for probe")
        }
        if options.deviceAddress != nil && !["services", "probe", "diagnose", "pair", "fetch"].contains(command) {
            throw CLIError.usage("--device is supported only for services, probe, diagnose, pair and fetch")
        }
        if command == "fetch", options.area == nil {
            throw CLIError.usage("fetch requires an area")
        }
        return options
    }

    /// Redacted device label for meta.json: the macOS name only, no address.
    private static func deviceName(address: String) -> String {
        (try? BluetoothClient.resolveDevice(address).nameOrAddress) ?? "Unknown device"
    }

    static func parseDate(_ value: String?) throws -> Date? {
        guard let value, !value.isEmpty else { return nil }
        if value.lowercased().hasSuffix("d"), let days = Double(value.dropLast()), days > 0 {
            return Date().addingTimeInterval(-days * 24 * 60 * 60)
        }
        let iso = ISO8601DateFormatter()
        if let date = iso.date(from: value) { return date }
        let day = DateFormatter()
        day.dateFormat = "yyyy-MM-dd"
        day.timeZone = TimeZone.current
        if let date = day.date(from: value) { return date }
        throw CLIError.usage("Unrecognized date \(value); use YYYY-MM-DD, ISO 8601 or a day offset such as 7d")
    }

    private static func requiredAddress(_ options: Options) throws -> String {
        guard let address = options.deviceAddress else {
            throw CLIError.usage("\(options.command) requires --device <Bluetooth-address>")
        }
        return address
    }

    private static func emit(_ object: [String: Any], json: Bool, human: () -> Void) {
        guard json else { human(); return }
        do {
            let data = try JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
            print(String(decoding: data, as: UTF8.self))
        } catch {
            fputs("Could not encode JSON output: \(error.localizedDescription)\n", stderr)
            human()
        }
    }

    private static func printUsage(to handle: UnsafeMutablePointer<FILE> = stdout) {
        fputs("""
        Huawei Fit 4 macOS CLI PoC

        Usage:
          huawei-fit account status [--json]
          huawei-fit credentials status [--device address] [--json]
          huawei-fit credentials migrate --device <address> [--json]
          huawei-fit diagnose --device <address>
          huawei-fit fetch <area> --device <address> [--since date] [--until date] [--out dir] [--json]
                 areas: capabilities device activity sleep workouts alarms watchfaces apps music contacts files p2p all
          huawei-fit pair --device <address> --confirm-same-account-pair [--timeout seconds]
          huawei-fit doctor
          huawei-fit devices [--json]
          huawei-fit scan [--timeout seconds] [--json]
          huawei-fit services --device <address> [--timeout seconds] [--json]
          huawei-fit probe --device <address> [--timeout seconds] [--capture path] [--json]

        probe sends one unencrypted DeviceConfig/LinkParams (service 0x01, command 0x01)
        request only. It does not authenticate, sync, pair through an API, or reset the watch.
        The Huawei user ID is read from HUAWEI_USER_ID (environment, else the nearest .env); it is only shown masked.
        pair authenticates (first bind, resume or reconnect) and sends the account ID; no time/settings/sync/reset.
        diagnose reads only state macOS already has. HUAWEI_FIT_TRACE=1 prints a redacted wire trace.
        fetch reads health data with the stored credential (never binds) and writes samples under --out.
        Dates accept YYYY-MM-DD, ISO 8601, or a day offset such as 7d.
        Cancel any unexpected pairing/transfer/reset prompt.
        """, handle)
    }
}

private enum CLIError: Error, LocalizedError {
    case usage(String)
    var errorDescription: String? {
        if case .usage(let message) = self { return message }
        return nil
    }
}

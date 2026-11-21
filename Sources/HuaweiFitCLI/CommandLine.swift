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
}

enum CLI {
    static func run(arguments: [String]) throws {
        if arguments.first == "account" {
            try runAccount(arguments: Array(arguments.dropFirst()))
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
            let store = KeychainHuaweiCredentialStore()
            let accountID = try HuaweiAccountSource.resolve().accountID
            fputs("Same-account pairing with \(HuaweiAccountID.masked(accountID)). Accept a pairing confirmation on the watch if shown; DECLINE any reset/restore prompt. No retries.\n", stderr)
            let result = try PairingClient.pairSameAccount(
                address: address, timeout: options.timeout, accountID: accountID, store: store
            ) { stage in fputs("… \(stage)\n", stderr) }
            emit(result, json: true) {}

        case "diagnose":
            let address = try requiredAddress(options)
            var result = BluetoothClient.diagnose(address: address)
            result["credentialState"] = credentialState(address: address)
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
        let lifecycle = HuaweiCredentialLifecycle(store: KeychainHuaweiCredentialStore())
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
            case "--capture":
                index += 1
                guard index < arguments.count, !arguments[index].isEmpty else { throw CLIError.usage("--capture requires a file path") }
                options.capturePath = arguments[index]
            default:
                throw CLIError.usage("Unknown option: \(argument)")
            }
            index += 1
        }

        if options.capturePath != nil && command != "probe" {
            throw CLIError.usage("--capture is supported only for probe")
        }
        if options.deviceAddress != nil && !["services", "probe", "diagnose", "pair"].contains(command) {
            throw CLIError.usage("--device is supported only for services and probe")
        }
        return options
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
          huawei-fit diagnose --device <address>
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

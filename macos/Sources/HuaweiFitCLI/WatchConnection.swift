import Foundation
import HuaweiWatchCore
import HuaweiWatchData
import HuaweiWatchMacBT

/// A live, authenticated connection whose data channel can be used by the readers.
struct AuthenticatedWatchConnection {
    let deviceName: String
    let deviceAddress: String
    let transport: HuaweiBluetoothSession
    let wire: HuaweiCommandSession
    let channel: HuaweiDataChannel
    let capabilities: HuaweiCapabilities
    let intent: String
    let authenticationPath: String
    var ignoredPushes: [(service: UInt8, command: UInt8)] { wire.ignoredPushes }

    func close() {
        channel.close()
        transport.close()
    }
}

enum WatchConnectionError: Error, LocalizedError {
    case credentialRequired

    var errorDescription: String? {
        switch self {
        case .credentialRequired:
            return "No verified credential for this account/watch. Run `pair --confirm-same-account-pair` first; fetch never binds or finishes a pending bind."
        }
    }
}

enum WatchConnection {
    /// The first build of the CLI stored the watch secret in Keychain. If the file store has no
    /// credential for this watch, copy the Keychain records once and remove them, so later runs
    /// never prompt. A missing permission simply leaves the file store empty.
    static func migrateLegacyKeychainIfNeeded(deviceAddress: String, to store: FileHuaweiCredentialStore) throws {
        if try store.read(.persistentAuthCredential, deviceAddress: deviceAddress) != nil { return }
        if try store.read(.pendingAuthCredential, deviceAddress: deviceAddress) != nil { return }
        let keychain = KeychainHuaweiCredentialStore()
        guard let persistent = try? keychain.read(.persistentAuthCredential, deviceAddress: deviceAddress),
              persistent != nil else { return }
        let result = try HuaweiCredentialMigration.migrate(
            deviceAddress: deviceAddress, from: keychain, to: store
        )
        if case .migrated(let slots) = result {
            fputs("… moved \(slots.joined(separator: ", ")) out of Keychain into \(store.url.path)\n", stderr)
        }
    }

    /// Opens RFCOMM, authenticates with the stored credential and discovers capabilities.
    /// `allowBind` is false for reads: they must never change the watch's trust state.
    static func open(
        address: String,
        timeout: TimeInterval,
        accountID: String,
        allowBind: Bool,
        progress: (String) -> Void
    ) throws -> AuthenticatedWatchConnection {
        let device = try BluetoothClient.resolveDevice(address)
        let deviceAddress = BluetoothClient.canonicalAddress(device)
        let store = FileHuaweiCredentialStore()
        try migrateLegacyKeychainIfNeeded(deviceAddress: deviceAddress, to: store)
        let credentials = HuaweiCredentialLifecycle(store: store)

        let intent: HuaweiPairingIntent
        if try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) != nil {
            intent = .reconnect
        } else if allowBind,
                  try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) != nil {
            intent = .resumeBind
        } else if allowBind {
            intent = .firstBind
        } else {
            throw WatchConnectionError.credentialRequired
        }
        let intentName: String = {
            switch intent {
            case .firstBind: return "firstBind"
            case .reconnect: return "reconnect"
            case .resumeBind: return "resumeBind"
            }
        }()

        let identity: HuaweiClientIdentity
        if let existing = try store.clientIdentity(deviceAddress: deviceAddress) {
            identity = existing
        } else {
            identity = try HuaweiClientIdentity.generate()
            try store.saveClientIdentity(identity, deviceAddress: deviceAddress)
        }

        var nextRequestID = UInt64(Date().timeIntervalSince1970 * 1000)
        let transport = HuaweiBluetoothSession(device: device, timeout: timeout)
        progress("opening RFCOMM")
        do {
            try transport.connect()
        } catch {
            transport.close()
            throw error
        }
        do {
            let wire = try transport.makeCommandSession()
            // Read sessions must survive unsolicited pushes at any point, including mid-auth.
            wire.ignoresUnhandledPushes = !allowBind
            var state = HuaweiPairingStateMachine()
            // First bind waits for on-watch confirmation (Gadgetbridge allows 30 s for that step).
            let overallDeadline = ProcessInfo.processInfo.systemUptime + max(timeout, 20) + 60

            progress("authenticating (\(intentName))")
            let authenticated = try HuaweiAuthenticationCoordinator.authenticate(
                using: wire,
                state: &state,
                intent: intent,
                accountID: accountID,
                deviceAddress: deviceAddress,
                clientIdentity: identity,
                credentials: credentials,
                // The intent above already guarantees that a read-only connection only ever
                // reconnects with the verified credential; it never binds or submits an account.
                explicitConsent: true,
                deviceStatusRequired: true,
                legacyBondPolicy: .notRequired,
                phoneModel: "Mac",
                requestID: {
                    defer { nextRequestID += 1 }
                    return nextRequestID
                },
                overallDeadline: overallDeadline
            )
            progress("authenticated via \(authenticated.authenticationPath.rawValue)")

            let channel = try HuaweiDataChannel(
                wire: wire,
                key: authenticated.transactionKey,
                encryptionMethod: authenticated.encryptionMethod,
                supportType: authenticated.supportType,
                initialCounter: authenticated.encryptionCounter,
                requestTimeout: max(timeout, 10)
            )
            progress("discovering capabilities")
            let probe = try HuaweiCapabilityProbe.discoverAll(using: channel, overallDeadline: overallDeadline)
            return AuthenticatedWatchConnection(
                deviceName: device.nameOrAddress ?? "Unknown device",
                deviceAddress: deviceAddress,
                transport: transport,
                wire: wire,
                channel: channel,
                capabilities: probe.capabilities,
                intent: intentName,
                authenticationPath: authenticated.authenticationPath.rawValue
            )
        } catch {
            transport.close()
            throw error
        }
    }
}

import Foundation
import IOBluetooth
import HuaweiWatchCore
import HuaweiWatchData
import HuaweiWatchMacBT

/// Same-account pairing orchestration: Bluetooth transport from HuaweiWatchMacBT, protocol and
/// credential lifecycle from HuaweiWatchCore, account command from HuaweiWatchData.
enum PairingClient {
    /// One same-account pairing attempt following Gadgetbridge's BR path for the Watch Fit 4:
    /// LinkParams → DeviceStatus → SecurityNegotiation → (PIN) → HiChain auth/bind → encrypted
    /// capability discovery → account 0x1A/0x05. No time/settings/sync/reset command is sent.
    /// Never retries. `progress` receives redacted stage names only.
    static func pairSameAccount(
        address: String,
        timeout: TimeInterval,
        accountID: String,
        store: KeychainHuaweiCredentialStore,
        progress: (String) -> Void
    ) throws -> [String: Any] {
        let device = try BluetoothClient.resolveDevice(address)
        let deviceAddress = BluetoothClient.canonicalAddress(device)
        let credentials = HuaweiCredentialLifecycle(store: store)
        let intent: HuaweiPairingIntent
        if try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) != nil {
            intent = .reconnect
        } else if try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) != nil {
            intent = .resumeBind
        } else {
            intent = .firstBind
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
        try transport.connect()
        defer { transport.close() }
        let wire = try transport.makeCommandSession()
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

        let encrypted = try authenticated.makeEncryptedSession(wire: wire)
        progress("discovering capabilities")
        let capabilities = try HuaweiSameAccountPairingFlow.discoverCapabilities(
            using: encrypted, state: &state, overallDeadline: overallDeadline
        )
        progress("submitting configured account")
        let accountResponse: String
        do {
            let report = try HuaweiSameAccountPairingFlow.submitSameAccount(
                accountID: accountID,
                capabilities: capabilities,
                using: encrypted,
                state: &state,
                explicitConsent: true,
                overallDeadline: overallDeadline
            )
            accountResponse = report.assessment == .receivedButUnclassified ? "receivedButUnclassified" : "unknown"
        } catch HuaweiCommandSessionError.timeout {
            // Authentication already succeeded and the credential is stored; only the reply is missing.
            accountResponse = "sentNoReplyBeforeTimeout"
        }
        return [
            "device": device.nameOrAddress ?? "Unknown device",
            "intent": intentName,
            "authenticationPath": authenticated.authenticationPath.rawValue,
            "authenticated": true,
            "accountSubmitted": true,
            "accountResponse": accountResponse,
            "stages": state.history.map(\.rawValue),
            "settingsOrTimeWritten": false,
        ]
    }
}

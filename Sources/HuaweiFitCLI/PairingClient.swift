import Foundation
import HuaweiWatchCore
import HuaweiWatchData
import HuaweiWatchMacBT

/// Same-account pairing orchestration: transport from HuaweiWatchMacBT, protocol and credential
/// lifecycle from HuaweiWatchCore, account command from HuaweiWatchData.
enum PairingClient {
    /// One same-account pairing attempt following Gadgetbridge's BR path for the Watch Fit 4:
    /// LinkParams → DeviceStatus → SecurityNegotiation → (PIN) → HiChain auth/bind → encrypted
    /// capability discovery → account 0x1A/0x05. No time/settings/sync/reset command is sent.
    /// Never retries. `progress` receives redacted stage names only.
    static func pairSameAccount(
        address: String,
        timeout: TimeInterval,
        accountID: String,
        progress: (String) -> Void
    ) throws -> [String: Any] {
        let connection = try WatchConnection.open(
            address: address,
            timeout: timeout,
            accountID: accountID,
            allowBind: true,
            progress: progress
        )
        defer { connection.close() }

        progress("submitting configured account")
        let accountResponse: String
        var submitError: Error?
        do {
            let report = try HuaweiSameAccountPairingFlow.submitSameAccount(
                accountID: accountID,
                capabilities: connection.capabilities,
                using: connection.channel,
                explicitConsent: true
            )
            accountResponse = report.assessment == .receivedButUnclassified ? "receivedButUnclassified" : "unknown"
        } catch HuaweiCommandSessionError.timeout {
            // Authentication already succeeded and the credential is stored; only the reply is missing.
            accountResponse = "sentNoReplyBeforeTimeout"
        } catch {
            submitError = error
            accountResponse = "error"
        }
        if let submitError { throw submitError }

        return [
            "device": connection.deviceName,
            "intent": connection.intent,
            "authenticationPath": connection.authenticationPath,
            "authenticated": true,
            "accountSubmitted": true,
            "accountResponse": accountResponse,
            "supportedServices": connection.capabilities.supportedServices.sorted().map { String(format: "0x%02x", $0) },
            "expandedCapabilityCount": connection.capabilities.expandedCapabilityIDs.count,
            "settingsOrTimeWritten": false,
        ]
    }
}

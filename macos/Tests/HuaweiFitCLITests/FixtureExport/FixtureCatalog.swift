import Foundation

/// Every suite the exporter owns, in a stable order.
enum FixtureCatalog {
    static func suites() throws -> [FixtureSuite] {
        try ProtoFixtures.documents()
            + CryptoFixtures.documents()
            + CodecFixtures.documents()
            + AuthFixtures.documents()
            + DataFixtures.documents()
            + FileFixtures.documents()
            + CredentialFixtures.documents()
    }

    static let expectedIdentifiers: Set<String> = [
        "proto.crc16", "proto.tlv", "proto.frame",
        "codec.link-params", "codec.device-status", "codec.security-negotiation",
        "codec.capabilities", "codec.account", "codec.device-info", "codec.error-7f",
        "crypto.envelope", "crypto.pin", "crypto.digest", "crypto.bond-key",
        "crypto.next-iv", "crypto.pbkdf2-hmac",
        "auth.hichain-classic-first-bind", "auth.hichain-classic-reconnect",
        "auth.hichain-classic-resume-bind", "auth.hichain-classic-bad-proof",
        "auth.hichain-lite", "auth.legacy",
        "data.activity", "data.sleep", "data.workouts", "data.alarms", "data.watchfaces",
        "data.apps", "data.music", "data.contacts", "data.p2p", "data.file-transfer",
        "files.sequence-data", "files.stress", "files.ecg", "files.gps", "files.pdr",
        "credentials.file-store",
    ]
}

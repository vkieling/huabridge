import Foundation
@testable import HuaweiWatchCore

// Crypto fixtures: transaction envelope (CBC/GCM), PIN decryption, digest secrets, bond keys,
// counter IVs and the HiChain Lite PBKDF2/HMAC digest. Expected values come from
// HuaweiTransactionCrypto and HuaweiAuthenticationExchanges.
// Sources: TransactionCryptoTests.swift, AuthenticationExchangeTests.swift,
// AuthenticationAndAccountTests.swift; HuaweiTransactionCrypto.swift, HuaweiAuthentication.swift,
// HuaweiEnvelopeCipher.swift; spec HuaweiCrypto.java / HuaweiPacket.java.

enum CryptoFixtures {
    static func documents() -> [FixtureSuite] {
        [envelope(), pin(), digest(), bondKey(), nextIV(), pbkdf2HMAC()]
    }

    private static func envelope() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CryptoFixtures.swift"
        var cases: [FixtureCase] = []

        let cbcKey = FixtureJSON.data(hex: "2b7e151628aed2a6abf7158809cf4f3c")
        let cbcIV = FixtureJSON.data(hex: "000102030405060708090a0b0c0d0e0f")
        let cbcPlaintext = FixtureJSON.data(hex: "6bc1bee22e409f96e93d7e117393172a")
        let cbcCiphertext = try! HuaweiTransactionCrypto.encrypt(cbcPlaintext, key: cbcKey, method: 0x00, iv: cbcIV)
        let cbcEnvelope = try! HuaweiTransactionCrypto.encryptEnvelope(plaintext: cbcPlaintext, key: cbcKey, method: 0x00, iv: cbcIV)
        cases.append(FixtureCase(
            name: "cbc-encrypt-nist-block",
            source: "TransactionCryptoTests.testAESCBCAgainstNISTBlockAndPKCS7RoundTrip",
            input: ["operation": "encrypt", "plaintextHex": FixtureJSON.hex(cbcPlaintext),
                    "keyHex": FixtureJSON.hex(cbcKey), "ivHex": FixtureJSON.hex(cbcIV), "method": 0x00],
            expected: ["ciphertextHex": FixtureJSON.hex(cbcCiphertext),
                       "envelopeHex": FixtureJSON.hex(cbcEnvelope)]
        ))
        cases.append(FixtureCase(
            name: "cbc-decrypt-nist-block",
            source: "TransactionCryptoTests.testAESCBCAgainstNISTBlockAndPKCS7RoundTrip",
            input: ["operation": "decrypt", "ciphertextHex": FixtureJSON.hex(cbcCiphertext),
                    "keyHex": FixtureJSON.hex(cbcKey), "ivHex": FixtureJSON.hex(cbcIV), "method": 0x00],
            expected: ["plaintextHex": FixtureJSON.hex(cbcPlaintext)]
        ))
        cases.append(FixtureCase(
            name: "cbc-decrypt-envelope",
            source: "HuaweiTransactionCrypto.decryptEnvelope",
            input: ["operation": "decryptEnvelope", "payloadHex": FixtureJSON.hex(cbcEnvelope),
                    "keyHex": FixtureJSON.hex(cbcKey), "method": 0x00],
            expected: ["plaintextHex": FixtureJSON.hex(cbcPlaintext)]
        ))

        let gcmKey = Data(repeating: 0, count: 16)
        let gcmIV = Data(repeating: 0, count: 12)
        let gcmEmpty = try! HuaweiTransactionCrypto.encrypt(Data(), key: gcmKey, method: 0x01, iv: gcmIV)
        let gcmEmptyEnvelope = try! HuaweiTransactionCrypto.encryptEnvelope(plaintext: Data(), key: gcmKey, method: 0x01, iv: gcmIV)
        cases.append(FixtureCase(
            name: "gcm-encrypt-empty-nist-vector",
            source: "TransactionCryptoTests.testAESGCMAgainstNISTEmptyMessageVectorAndRejectsTampering",
            input: ["operation": "encrypt", "plaintextHex": "",
                    "keyHex": FixtureJSON.hex(gcmKey), "ivHex": FixtureJSON.hex(gcmIV), "method": 0x01],
            expected: ["ciphertextHex": FixtureJSON.hex(gcmEmpty),
                       "envelopeHex": FixtureJSON.hex(gcmEmptyEnvelope)]
        ))
        cases.append(FixtureCase(
            name: "gcm-decrypt-empty-nist-vector",
            source: "TransactionCryptoTests.testAESGCMAgainstNISTEmptyMessageVectorAndRejectsTampering",
            input: ["operation": "decrypt", "ciphertextHex": FixtureJSON.hex(gcmEmpty),
                    "keyHex": FixtureJSON.hex(gcmKey), "ivHex": FixtureJSON.hex(gcmIV), "method": 0x01],
            expected: ["plaintextHex": ""]
        ))

        let supportKey = Data(repeating: 0x31, count: 16)
        let supportIV = Data(repeating: 0x42, count: 16)
        let supportPlaintext = HuaweiTLV.encode([(0x01, Data([0x7f, 0x00])), (0x02, Data("account".utf8))])
        let supportEnvelope = try! HuaweiTransactionCrypto.encryptEnvelope(
            plaintext: supportPlaintext, key: supportKey, method: 0x01, iv: supportIV
        )
        cases.append(FixtureCase(
            name: "gcm-encrypt-envelope-for-support-type-4",
            source: "TransactionCryptoTests.testHuaweiEnvelopeRoundTripsAndRejectsDuplicateSecurityFields",
            input: ["operation": "encryptEnvelope", "plaintextHex": FixtureJSON.hex(supportPlaintext),
                    "keyHex": FixtureJSON.hex(supportKey), "ivHex": FixtureJSON.hex(supportIV), "method": 0x01],
            expected: ["envelopeHex": FixtureJSON.hex(supportEnvelope)]
        ))
        cases.append(FixtureCase(
            name: "gcm-decrypt-envelope-for-support-type-4",
            source: "TransactionCryptoTests.testHuaweiEnvelopeRoundTripsAndRejectsDuplicateSecurityFields",
            input: ["operation": "decryptEnvelope", "payloadHex": FixtureJSON.hex(supportEnvelope),
                    "keyHex": FixtureJSON.hex(supportKey), "method": 0x01],
            expected: ["plaintextHex": FixtureJSON.hex(supportPlaintext)]
        ))

        let tampered = fixtureAttempt {
            var bytes = gcmEmpty
            bytes[bytes.startIndex] ^= 0x01
            return try HuaweiTransactionCrypto.decrypt(bytes, key: gcmKey, method: 0x01, iv: gcmIV)
        }
        cases.append(FixtureCase(
            name: "gcm-decrypt-rejects-tampered-tag",
            source: "TransactionCryptoTests.testAESGCMAgainstNISTEmptyMessageVectorAndRejectsTampering",
            input: ["operation": "decrypt", "ciphertextHex": FixtureJSON.hex(tamperedCiphertext(gcmEmpty)),
                    "keyHex": FixtureJSON.hex(gcmKey), "ivHex": FixtureJSON.hex(gcmIV), "method": 0x01],
            expected: tampered.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["plaintextHex": ""]
        ))

        let duplicate = fixtureAttempt {
            var duplicated = supportEnvelope
            duplicated.append(HuaweiTLV.encode([(0x7c, Data([0x01]))]))
            return try HuaweiTransactionCrypto.decryptEnvelope(payload: duplicated, key: supportKey, method: 0x01)
        }
        cases.append(FixtureCase(
            name: "decrypt-envelope-rejects-duplicate-marker",
            source: "TransactionCryptoTests.testHuaweiEnvelopeRoundTripsAndRejectsDuplicateSecurityFields",
            input: ["operation": "decryptEnvelope", "payloadHex": FixtureJSON.hex(supportEnvelope) + "7c0101",
                    "keyHex": FixtureJSON.hex(supportKey), "method": 0x01],
            expected: duplicate.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["plaintextHex": ""]
        ))

        let unsupported = fixtureAttempt {
            try HuaweiTransactionCrypto.encrypt(Data([0x01]), key: cbcKey, method: 0x05, iv: cbcIV)
        }
        cases.append(FixtureCase(
            name: "encrypt-rejects-unsupported-method",
            source: "HuaweiTransactionCrypto.crypt method guard",
            input: ["operation": "encrypt", "plaintextHex": "01", "keyHex": FixtureJSON.hex(cbcKey),
                    "ivHex": FixtureJSON.hex(cbcIV), "method": 0x05],
            expected: unsupported.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["ciphertextHex": ""]
        ))

        let shortKey = fixtureAttempt {
            try HuaweiTransactionCrypto.encrypt(Data([0x01]), key: Data([0x01, 0x02]), method: 0x00, iv: cbcIV)
        }
        cases.append(FixtureCase(
            name: "encrypt-rejects-invalid-key-length",
            source: "HuaweiTransactionCrypto.crypt key-length guard",
            input: ["operation": "encrypt", "plaintextHex": "01", "keyHex": "0102",
                    "ivHex": FixtureJSON.hex(cbcIV), "method": 0x00],
            expected: shortKey.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["ciphertextHex": ""]
        ))

        let inspect: [(String, Data, Bool)] = [
            ("is-envelope-plaintext", supportPlaintext, false),
            ("is-envelope-encrypted", supportEnvelope, true),
        ]
        for (name, payload, expected) in inspect {
            cases.append(FixtureCase(
                name: name,
                source: "HuaweiEnvelopeCipher.isEncryptedEnvelope",
                input: ["operation": "inspect", "payloadHex": FixtureJSON.hex(payload)],
                expected: ["isEncrypted": expected]
            ))
        }

        return FixtureSuite(group: "crypto", name: "envelope", generatedBy: generatedBy, cases: cases)
    }

    private static func tamperedCiphertext(_ data: Data) -> Data {
        var bytes = data
        if !bytes.isEmpty { bytes[bytes.startIndex] ^= 0x01 }
        return bytes
    }

    private static func pin() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CryptoFixtures.swift"
        var cases: [FixtureCase] = []
        let pinData = Data("123456".utf8)
        let iv = Data(repeating: 0x5c, count: 16)

        for (name, authVersion, method) in [
            ("decrypt-pin-auth-v1", UInt8(0x01), UInt8(0x00)),
            ("decrypt-pin-auth-v3", UInt8(0x03), UInt8(0x00)),
            ("decrypt-pin-auth-v4", UInt8(0x04), UInt8(0x00)),
        ] {
            let secret = try! HuaweiTransactionCrypto.digestSecret(for: authVersion)
            let ciphertext = try! HuaweiTransactionCrypto.encrypt(pinData, key: secret, method: method, iv: iv)
            let payload = HuaweiTLV.encode([(0x01, ciphertext), (0x02, iv)])
            let decrypted = try! HuaweiAuthenticationExchanges.parsePinCode(
                payload, authVersion: authVersion, encryptionMethod: method
            )
            cases.append(FixtureCase(
                name: name,
                source: "AuthenticationExchangeTests.testPINResponseIsDecryptedWithVersionSpecificDigestSecret",
                input: ["payloadHex": FixtureJSON.hex(payload), "authVersion": Int(authVersion), "encryptionMethod": Int(method)],
                expected: ["pinHex": FixtureJSON.hex(decrypted), "pinUtf8": String(decoding: decrypted, as: UTF8.self)]
            ))
        }

        let secret = try! HuaweiTransactionCrypto.digestSecret(for: 0x03)
        let ciphertext = try! HuaweiTransactionCrypto.encrypt(pinData, key: secret, method: 0x00, iv: iv)
        let valid = HuaweiTLV.encode([(0x01, ciphertext), (0x02, iv)])
        let duplicate = valid + HuaweiTLV.encode([(0x02, iv)])
        let duplicateAttempt = fixtureAttempt {
            try HuaweiAuthenticationExchanges.parsePinCode(duplicate, authVersion: 0x03, encryptionMethod: 0x00)
        }
        cases.append(FixtureCase(
            name: "decrypt-pin-rejects-duplicate-iv",
            source: "AuthenticationExchangeTests.testPINResponseIsDecryptedWithVersionSpecificDigestSecret",
            input: ["payloadHex": FixtureJSON.hex(duplicate), "authVersion": 0x03, "encryptionMethod": 0x00],
            expected: duplicateAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["pinHex": ""]
        ))

        let badVersion = fixtureAttempt {
            try HuaweiAuthenticationExchanges.parsePinCode(valid, authVersion: 0x07, encryptionMethod: 0x00)
        }
        cases.append(FixtureCase(
            name: "decrypt-pin-rejects-unknown-auth-version",
            source: "HuaweiTransactionCrypto.decryptPIN auth-version guard",
            input: ["payloadHex": FixtureJSON.hex(valid), "authVersion": 0x07, "encryptionMethod": 0x00],
            expected: badVersion.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["pinHex": ""]
        ))

        return FixtureSuite(group: "crypto", name: "pin", generatedBy: generatedBy, cases: cases)
    }

    private static func digest() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CryptoFixtures.swift"
        var cases: [FixtureCase] = []

        for version in [UInt8(0x01), 0x02, 0x03, 0x04] {
            let secret = try! HuaweiTransactionCrypto.digestSecret(for: version)
            cases.append(FixtureCase(
                name: "digest-secret-auth-v\(version)",
                source: "HuaweiTransactionCrypto.digestSecret",
                input: ["authVersion": Int(version)],
                expected: ["secretHex": FixtureJSON.hex(secret)]
            ))
        }
        let unsupported = fixtureAttempt { try HuaweiTransactionCrypto.digestSecret(for: 0x05) }
        cases.append(FixtureCase(
            name: "digest-secret-rejects-unknown-version",
            source: "HuaweiTransactionCrypto.digestSecret",
            input: ["authVersion": 0x05],
            expected: unsupported.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["secretHex": ""]
        ))

        let serverNonce = Data(0..<16)
        let clientNonce = Data(16..<32)
        let casesInput: [(String, UInt8, UInt8, UInt8, Data?, String)] = [
            ("legacy-challenge-auth-v1", 0x01, 0x00, 0x00, nil,
             "AuthenticationAndAccountTests.testLegacyAuthenticationChallengeMatchesReferenceDigestAndVerifiesResponse"),
            ("legacy-challenge-auth-v4", 0x04, 0x00, 0x00, nil,
             "HuaweiLegacyAuthentication.makeExchange authVersion 0x04"),
            ("hichain-lite-challenge-auth-v2", 0x02, 0x02, 0x00, Data(0..<16),
             "AuthenticationAndAccountTests.testHiChainLiteVersionTwoRequiresAndUsesSixteenByteCredential"),
        ]
        for (name, authVersion, authMode, algorithm, secretKey, source) in casesInput {
            let parameters = linkParameters(authVersion: authVersion)
            let exchange = try! HuaweiLegacyAuthentication.makeExchange(
                parameters: parameters,
                authMode: authMode,
                authAlgorithm: algorithm,
                secretKey: secretKey,
                clientNonce: clientNonce
            )
            let request = try! HuaweiTLV.parse(exchange.requestPayload)
            var input: [String: Any] = [
                "authVersion": Int(authVersion),
                "authMode": Int(authMode),
                "authAlgorithm": Int(algorithm),
                "serverNonceHex": FixtureJSON.hex(serverNonce),
                "clientNonceHex": FixtureJSON.hex(clientNonce),
            ]
            if let secretKey { input["secretKeyHex"] = FixtureJSON.hex(secretKey) }
            cases.append(FixtureCase(
                name: name,
                source: source,
                input: input,
                expected: [
                    "requestPayloadHex": FixtureJSON.hex(exchange.requestPayload),
                    "challengeHex": FixtureJSON.hex(request.firstValue(for: 0x01) ?? Data()),
                    "nonceFieldHex": FixtureJSON.hex(request.firstValue(for: 0x02) ?? Data()),
                    "firstKeyHex": FixtureJSON.hex(exchange.firstKey),
                ]
            ))
        }

        return FixtureSuite(group: "crypto", name: "digest", generatedBy: generatedBy, cases: cases)
    }

    private static func pbkdf2HMAC() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CryptoFixtures.swift"
        var cases: [FixtureCase] = []
        let serverNonce = Data(0..<16)
        let clientNonce = Data(16..<32)

        let vectors: [(String, UInt8, UInt8, UInt8, Data, String)] = [
            ("hichain-lite-hmac-auth-v1", 0x01, 0x02, 0x00, Data(0..<16),
             "AuthenticationAndAccountTests.testLegacyAuthenticationChallengeMatchesReferenceDigestAndVerifiesResponse (HiChain Lite HMAC branch)"),
            ("hichain-lite-pbkdf2-auth-v1", 0x01, 0x02, 0x01, Data(0..<16),
             "AuthenticationAndAccountTests.testHiChainLitePBKDFChallengeMatchesReferenceVector"),
            ("hichain-lite-pbkdf2-auth-v3", 0x03, 0x02, 0x01, Data(repeating: 0x5a, count: 16),
             "HuaweiLegacyAuthentication.hiChainLiteDigest PBKDF2 branch for auth version 3"),
        ]
        for (name, authVersion, authMode, algorithm, secretKey, source) in vectors {
            let exchange = try! HuaweiLegacyAuthentication.makeExchange(
                parameters: linkParameters(authVersion: authVersion),
                authMode: authMode,
                authAlgorithm: algorithm,
                secretKey: secretKey,
                clientNonce: clientNonce
            )
            let request = try! HuaweiTLV.parse(exchange.requestPayload)
            cases.append(FixtureCase(
                name: name,
                source: source,
                input: [
                    "authVersion": Int(authVersion),
                    "authMode": Int(authMode),
                    "authAlgorithm": Int(algorithm),
                    "serverNonceHex": FixtureJSON.hex(serverNonce),
                    "clientNonceHex": FixtureJSON.hex(clientNonce),
                    "secretKeyHex": FixtureJSON.hex(secretKey),
                ],
                expected: [
                    "requestPayloadHex": FixtureJSON.hex(exchange.requestPayload),
                    "challengeHex": FixtureJSON.hex(request.firstValue(for: 0x01) ?? Data()),
                    "firstKeyHex": FixtureJSON.hex(exchange.firstKey),
                ]
            ))
        }
        return FixtureSuite(group: "crypto", name: "pbkdf2-hmac", generatedBy: generatedBy, cases: cases)
    }

    private static func bondKey() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CryptoFixtures.swift"
        var cases: [FixtureCase] = []
        let vectors: [(String, UInt8, String)] = [
            ("auth-v1-colon-address", 0x01, "AA:BB:CC:DD:EE:FF"),
            ("auth-v3-compact-address", 0x03, "AABBCCDDEEFF"),
            ("auth-v2-lowercase-address", 0x02, "aa:bb:cc:dd:ee:01"),
            ("auth-v4-hyphen-address", 0x04, "AA-BB-CC-DD-EE-02"),
        ]
        for (name, version, address) in vectors {
            let derived = try! HuaweiTransactionCrypto.deriveBondEncryptionKey(authVersion: version, bluetoothAddress: address)
            cases.append(FixtureCase(
                name: name,
                source: "AuthenticationExchangeTests.testBondEncryptionKeyMatchesIndependentReferenceVector",
                input: ["authVersion": Int(version), "bluetoothAddress": address],
                expected: ["keyHex": FixtureJSON.hex(derived)]
            ))
        }
        let invalid = fixtureAttempt {
            try HuaweiTransactionCrypto.deriveBondEncryptionKey(authVersion: 0x01, bluetoothAddress: "not-an-address")
        }
        cases.append(FixtureCase(
            name: "rejects-invalid-address",
            source: "HuaweiTransactionCrypto.deriveBondEncryptionKey address guard",
            input: ["authVersion": 0x01, "bluetoothAddress": "not-an-address"],
            expected: invalid.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["keyHex": ""]
        ))
        let unsupported = fixtureAttempt {
            try HuaweiTransactionCrypto.deriveBondEncryptionKey(authVersion: 0x07, bluetoothAddress: "AA:BB:CC:DD:EE:FF")
        }
        cases.append(FixtureCase(
            name: "rejects-unknown-auth-version",
            source: "HuaweiTransactionCrypto.deriveBondEncryptionKey auth-version guard",
            input: ["authVersion": 0x07, "bluetoothAddress": "AA:BB:CC:DD:EE:FF"],
            expected: unsupported.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["keyHex": ""]
        ))
        return FixtureSuite(group: "crypto", name: "bond-key", generatedBy: generatedBy, cases: cases)
    }

    private static func nextIV() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CryptoFixtures.swift"
        var cases: [FixtureCase] = []
        let randomBytes = Data(0..<12)

        let counter = try! HuaweiTransactionCrypto.nextIV(counter: 0x0102_0304, supportType: 0x00) { _ in randomBytes }
        cases.append(FixtureCase(
            name: "counter-layout",
            source: "TransactionCryptoTests.testCounterIVMatchesReferenceLayoutAndWraps",
            input: ["counter": Int(0x0102_0304), "supportType": 0x00, "randomHex": FixtureJSON.hex(randomBytes)],
            expected: ["ivHex": FixtureJSON.hex(counter.iv), "nextCounter": Int(counter.nextCounter)]
        ))

        let wrapped = try! HuaweiTransactionCrypto.nextIV(counter: UInt32.max, supportType: 0x00) { _ in randomBytes }
        cases.append(FixtureCase(
            name: "counter-wraps-to-one",
            source: "TransactionCryptoTests.testCounterIVMatchesReferenceLayoutAndWraps",
            input: ["counter": Int(UInt32.max), "supportType": 0x00, "randomHex": FixtureJSON.hex(randomBytes)],
            expected: ["ivHex": FixtureJSON.hex(wrapped.iv), "nextCounter": Int(wrapped.nextCounter)]
        ))

        let gcmBytes = Data(repeating: 0x42, count: 16)
        let gcm = try! HuaweiTransactionCrypto.nextIV(counter: 7, supportType: 0x04) { _ in gcmBytes }
        cases.append(FixtureCase(
            name: "support-type-4-uses-raw-iv",
            source: "HuaweiTransactionCrypto.nextIV supportType 0x04 branch",
            input: ["counter": 7, "supportType": 0x04, "randomHex": FixtureJSON.hex(gcmBytes)],
            expected: ["ivHex": FixtureJSON.hex(gcm.iv), "nextCounter": Int(gcm.nextCounter)]
        ))

        let shortRandom = fixtureAttempt {
            try HuaweiTransactionCrypto.nextIV(counter: 1, supportType: 0x00) { count in Data(repeating: 0x01, count: count - 1) }
        }
        cases.append(FixtureCase(
            name: "rejects-short-counter-random",
            source: "HuaweiTransactionCrypto.nextIV random-length guard",
            input: ["counter": 1, "supportType": 0x00, "randomLength": 11],
            expected: shortRandom.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["ivHex": ""]
        ))
        let shortGCM = fixtureAttempt {
            try HuaweiTransactionCrypto.nextIV(counter: 1, supportType: 0x04) { count in Data(repeating: 0x01, count: count - 1) }
        }
        cases.append(FixtureCase(
            name: "rejects-short-support-type-4-random",
            source: "HuaweiTransactionCrypto.nextIV random-length guard",
            input: ["counter": 1, "supportType": 0x04, "randomLength": 15],
            expected: shortGCM.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["ivHex": ""]
        ))
        return FixtureSuite(group: "crypto", name: "next-iv", generatedBy: generatedBy, cases: cases)
    }

    private static func linkParameters(authVersion: UInt8) -> HuaweiLinkParametersValue {
        HuaweiLinkParametersValue(
            protocolVersion: 2,
            sliceSize: 244,
            mtu: 20,
            interval: 0,
            authVersion: authVersion,
            serverNonce: Data(0..<16),
            deviceSupportType: 0,
            authenticationAlgorithm: 0,
            bondState: 0,
            encryptionMethod: 0
        )
    }
}

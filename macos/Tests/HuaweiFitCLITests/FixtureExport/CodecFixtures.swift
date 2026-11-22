import Foundation
@testable import HuaweiWatchCore
@testable import HuaweiWatchData

// Codec fixtures: link parameters, DeviceStatus, security negotiation, capability discovery,
// the same-account command, DeviceConfig reads and the unified 0x7f error tag.
// Sources: ProtocolTests.swift, AuthenticationExchangeTests.swift, AuthenticationAndAccountTests.swift,
// DataReaderTests.swift; HuaweiProtocol.swift, HuaweiAuthentication.swift,
// HuaweiAuthenticationExchanges.swift, HuaweiCapabilityDiscovery.swift, HuaweiAccountCommand.swift,
// HuaweiDeviceReader.swift, HuaweiDataEncoding.swift.

enum CodecFixtures {
    static func documents() -> [FixtureSuite] {
        [linkParameters(), deviceStatus(), securityNegotiation(), capabilities(), account(), deviceInfo(), error7F()]
    }

    private static func linkParameters() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CodecFixtures.swift"
        let nonce = Data(0..<16)
        var cases: [FixtureCase] = []

        cases.append(FixtureCase(
            name: "request",
            source: "ProtocolTests.testLinkParametersRequestMatchesGadgetbridgeFrameLayout",
            input: ["service": 0x01, "command": 0x01],
            expected: ["payloadHex": FixtureJSON.hex(HuaweiLinkParameters.request())]
        ))

        let fit4 = HuaweiTLV.encode([
            (0x01, Data([0x02])),
            (0x02, Data([0x00, 0xf4])),
            (0x03, Data([0x00, 0x14])),
            (0x05, Data([0x00, 0x01]) + nonce),
            (0x07, Data([0x02])),
            (0x09, Data([0x00])),
        ])
        cases.append(linkCase(
            name: "fit4-reply-omits-tags-08-and-0c",
            source: "ProtocolTests.testLinkParameterDecoderDoesNotExposeServerNonce; HuaweiLinkParameters.parseTyped Fit 4 default",
            payload: fit4
        ))

        let fullSecurity = HuaweiTLV.encode([
            (0x01, Data([0x02])),
            (0x02, Data([0x0f, 0xfe])),
            (0x03, Data([0x00, 0x14])),
            (0x04, Data([0x00, 0x00])),
            (0x05, Data([0x00, 0x03]) + nonce),
            (0x07, Data([0x04])),
            (0x08, Data([0x01])),
            (0x09, Data([0x00])),
            (0x0c, Data([0x01])),
        ])
        cases.append(linkCase(
            name: "reply-with-all-security-tags",
            source: "HuaweiLinkParameters.parse and parseTyped",
            payload: fullSecurity
        ))

        let missingAuth = HuaweiTLV.encode([(0x01, Data([0x02]))])
        cases.append(linkCase(
            name: "missing-authentication-field",
            source: "ProtocolTests.testLinkParameterDecoderRequiresAuthenticationNonceField",
            payload: missingAuth
        ))

        let missingSupport = HuaweiTLV.encode([
            (0x01, Data([0x02])),
            (0x02, Data([0x00, 0xf4])),
            (0x05, Data([0x00, 0x01]) + nonce),
        ])
        cases.append(linkCase(
            name: "missing-device-support-type",
            source: "HuaweiLinkParameters.parseTyped optional support type",
            payload: missingSupport
        ))

        let duplicateSupport = HuaweiTLV.encode([
            (0x05, Data([0x00, 0x01]) + nonce),
            (0x07, Data([0x00])),
            (0x07, Data([0x02])),
        ])
        cases.append(linkCase(
            name: "duplicate-device-support-type",
            source: "ProtocolTests.testTypedLinkParametersRejectDuplicateSecurityFieldsAndUnexpectedNonceLength",
            payload: duplicateSupport
        ))

        let oversizedNonce = HuaweiTLV.encode([
            (0x05, Data([0x00, 0x01]) + Data(repeating: 0x5a, count: 17)),
        ])
        cases.append(linkCase(
            name: "oversized-server-nonce",
            source: "ProtocolTests.testTypedLinkParametersRejectDuplicateSecurityFieldsAndUnexpectedNonceLength",
            payload: oversizedNonce
        ))

        let sliceSizeOneByte = HuaweiTLV.encode([
            (0x02, Data([0x01])),
            (0x05, Data([0x00, 0x01]) + nonce),
        ])
        cases.append(linkCase(
            name: "slice-size-wrong-width",
            source: "HuaweiLinkParameters.bigEndianUInt16 width guard",
            payload: sliceSizeOneByte
        ))

        let duplicateAuth = HuaweiTLV.encode([
            (0x05, Data([0x00, 0x01]) + nonce),
            (0x05, Data([0x00, 0x01]) + nonce),
        ])
        cases.append(linkCase(
            name: "duplicate-authentication-field",
            source: "HuaweiLinkParameters.uniqueValue duplicate guard",
            payload: duplicateAuth
        ))

        return FixtureSuite(group: "codec", name: "link-params", generatedBy: generatedBy, cases: cases)
    }

    private static func linkCase(name: String, source: String, payload: Data) -> FixtureCase {
        var expected: [String: Any] = [:]
        let summary = fixtureAttempt { try HuaweiLinkParameters.parse(payload) }
        if let value = summary.value {
            expected["parse"] = value
        } else if let error = summary.error {
            expected["parseError"] = FixtureErrorKind.fixture(error)
        }
        let typed = fixtureAttempt { try HuaweiLinkParameters.parseTyped(payload) }
        if let value = typed.value {
            expected["typed"] = typedParameters(value)
        } else if let error = typed.error {
            expected["typedError"] = FixtureErrorKind.fixture(error)
        }
        return FixtureCase(
            name: name,
            source: source,
            input: ["payloadHex": FixtureJSON.hex(payload)],
            expected: expected
        )
    }

    private static func typedParameters(_ value: HuaweiLinkParametersValue) -> [String: Any] {
        var result: [String: Any] = [
            "authVersion": Int(value.authVersion),
            "serverNonceHex": FixtureJSON.hex(value.serverNonce),
        ]
        if let item = value.protocolVersion { result["protocolVersion"] = Int(item) }
        if let item = value.sliceSize { result["sliceSize"] = Int(item) }
        if let item = value.mtu { result["mtu"] = Int(item) }
        if let item = value.interval { result["interval"] = Int(item) }
        if let item = value.deviceSupportType { result["deviceSupportType"] = Int(item) }
        if let item = value.authenticationAlgorithm { result["authenticationAlgorithm"] = Int(item) }
        if let item = value.bondState { result["bondState"] = Int(item) }
        if let item = value.encryptionMethod { result["encryptionMethod"] = Int(item) }
        return result
    }

    private static func deviceStatus() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CodecFixtures.swift"
        var cases: [FixtureCase] = []

        func statusCase(_ name: String, payload: Data) -> FixtureCase {
            let attempt = fixtureAttempt { try HuaweiAuthenticationExchanges.parseDeviceStatus(payload) }
            var expected: [String: Any] = [:]
            if let value = attempt.value {
                switch value {
                case .notReported:
                    expected = ["status": "notReported"]
                case .reported(let status):
                    expected = ["status": "reported", "value": Int(status)]
                }
            } else if let error = attempt.error {
                expected = ["error": FixtureErrorKind.fixture(error)]
            }
            return FixtureCase(
                name: name,
                source: "AuthenticationExchangeTests.testDeviceStatusTreatsKnownReferenceValuesAndRejectsAmbiguity",
                input: ["payloadHex": FixtureJSON.hex(payload)],
                expected: expected
            )
        }

        cases.append(statusCase("empty-is-not-reported", payload: Data()))
        cases.append(statusCase("reported-zero", payload: HuaweiTLV.encode([(0x01, Data([0x00]))])))
        cases.append(statusCase("reported-one", payload: HuaweiTLV.encode([(0x01, Data([0x01]))])))
        cases.append(statusCase("ambiguous-two", payload: HuaweiTLV.encode([(0x01, Data([0x02]))])))
        cases.append(statusCase("duplicate-status", payload: HuaweiTLV.encode([
            (0x01, Data([0x00])), (0x01, Data([0x01])),
        ])))
        cases.append(statusCase("status-wrong-width", payload: HuaweiTLV.encode([(0x01, Data([0x00, 0x01]))])))
        return FixtureSuite(group: "codec", name: "device-status", generatedBy: generatedBy, cases: cases)
    }

    private static func securityNegotiation() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CodecFixtures.swift"
        var cases: [FixtureCase] = []

        let deviceUUID = Data([0xaa, 0xbb])
        let requests: [(String, UInt8, UInt8?, String)] = [
            ("request-auth-mode-1", 0x01, nil, "HuaweiSecurityNegotiation.requestPayload authMode 0x01"),
            ("request-auth-mode-2", 0x02, nil, "HuaweiSecurityNegotiation.requestPayload authMode 0x02"),
            ("request-auth-mode-2-encrypted", 0x02, 0x01,
             "AuthenticationAndAccountTests.testSecurityNegotiationPacketAndResponseParsing"),
            ("request-auth-mode-4", 0x04, 0x01, "HuaweiSecurityNegotiation.requestPayload authMode 0x04"),
        ]
        for (name, mode, encryption, source) in requests {
            let payload = HuaweiSecurityNegotiation.requestPayload(
                authMode: mode, deviceUUID: deviceUUID, phoneModel: "Mac", encryptionMethod: encryption
            )
            let tlv = try! HuaweiTLV.parse(payload)
            cases.append(FixtureCase(
                name: name,
                source: source,
                input: ["authMode": Int(mode), "deviceUUIDHex": FixtureJSON.hex(deviceUUID),
                        "phoneModel": "Mac", "encryptionMethod": encryption.map(Int.init) ?? 0],
                expected: ["payloadHex": FixtureJSON.hex(payload), "fields": FixtureJSON.fields(tlv)]
            ))
        }

        let responses: [(String, Data, String)] = [
            ("response-tag-01-mode-1", HuaweiTLV.encode([(0x01, Data([0x01]))]),
             "HuaweiSecurityNegotiation.parseResponse auth type 0x0186a0"),
            ("response-tag-01-mode-4-and-tag-02", HuaweiTLV.encode([
                (0x01, Data([0x04])), (0x02, Data([0x05])), (0x03, Data([0x10, 0x20])),
            ]), "AuthenticationAndAccountTests.testSecurityNegotiationPacketAndResponseParsing"),
            ("response-tag-02-plain", HuaweiTLV.encode([(0x02, Data([0x02]))]),
             "HuaweiSecurityNegotiation.parseResponse tag 0x02"),
            ("response-tag-7f-override", HuaweiTLV.encode([(0x02, Data([0x02])), (0x7f, Data([0x00]))]),
             "HuaweiSecurityNegotiation.parseResponse tag 0x7f override"),
            ("response-duplicate-tag-02", HuaweiTLV.encode([(0x02, Data([0x01])), (0x02, Data([0x02]))]),
             "AuthenticationAndAccountTests.testSecurityNegotiationRejectsDuplicateKnownFields"),
            ("response-tag-01-wrong-width", HuaweiTLV.encode([(0x01, Data([0x01, 0x02]))]),
             "HuaweiSecurityNegotiation.parseResponse width guard"),
        ]
        for (name, payload, source) in responses {
            let attempt = fixtureAttempt { try HuaweiSecurityNegotiation.parseResponse(payload) }
            var expected: [String: Any] = [:]
            if let value = attempt.value {
                expected["negotiatedAuthType"] = value.negotiatedAuthType
                if let nonce = value.responseNonce { expected["responseNonceHex"] = FixtureJSON.hex(nonce) }
            } else if let error = attempt.error {
                expected = ["error": FixtureErrorKind.fixture(error)]
            }
            cases.append(FixtureCase(
                name: name,
                source: source,
                input: ["payloadHex": FixtureJSON.hex(payload)],
                expected: expected
            ))
        }

        let paths: [(String, UInt8, Int?, String?)] = [
            ("select-legacy", 0x00, nil, "legacy"),
            ("select-hichain-for-0186a0", 0x02, 0x01_86_a0, "hiChain"),
            ("select-hichain-for-xor-04", 0x02, 0x05, "hiChain"),
            ("select-hichain-lite-1", 0x02, 0x01, "hiChainLite"),
            ("select-hichain-lite-2", 0x02, 0x02, "hiChainLite"),
        ]
        for (name, supportType, negotiated, _) in paths {
            let attempt = fixtureAttempt {
                try HuaweiAuthenticationPathSelector.select(deviceSupportType: supportType, negotiatedAuthType: negotiated)
            }
            var expected: [String: Any] = [:]
            if let value = attempt.value { expected["path"] = value.rawValue }
            if let error = attempt.error { expected = ["error": FixtureErrorKind.fixture(error)] }
            cases.append(FixtureCase(
                name: name,
                source: "AuthenticationAndAccountTests.testSecurityNegotiationPacketAndResponseParsing",
                input: ["deviceSupportType": Int(supportType), "negotiatedAuthType": negotiated ?? -1],
                expected: expected
            ))
        }
        let unsupported = fixtureAttempt {
            try HuaweiAuthenticationPathSelector.select(deviceSupportType: 0x02, negotiatedAuthType: 0x07)
        }
        cases.append(FixtureCase(
            name: "select-rejects-unknown-negotiated-type",
            source: "AuthenticationAndAccountTests.testSecurityNegotiationPacketAndResponseParsing",
            input: ["deviceSupportType": 0x02, "negotiatedAuthType": 0x07],
            expected: unsupported.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["path": ""]
        ))
        let unknownMode = fixtureAttempt {
            try HuaweiAuthenticationPathSelector.select(deviceSupportType: 0x05, negotiatedAuthType: 0x01)
        }
        cases.append(FixtureCase(
            name: "select-rejects-unknown-support-type",
            source: "HuaweiAuthenticationPathSelector.select support-type guard",
            input: ["deviceSupportType": 0x05, "negotiatedAuthType": 0x01],
            expected: unknownMode.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["path": ""]
        ))
        return FixtureSuite(group: "codec", name: "security-negotiation", generatedBy: generatedBy, cases: cases)
    }

    private static func capabilities() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CodecFixtures.swift"
        var cases: [FixtureCase] = []

        cases.append(FixtureCase(
            name: "supported-services-request",
            source: "HuaweiCapabilityDiscovery.supportedServicesRequestPayload",
            input: [:],
            expected: [
                "payloadHex": FixtureJSON.hex(HuaweiCapabilityDiscovery.supportedServicesRequestPayload()),
                "knownServiceCount": HuaweiCapabilityDiscovery.knownServices.count,
            ]
        ))

        let observed = Array(HuaweiCapabilityDiscovery.knownServices.prefix(27))
        let observedFlags = HuaweiCapabilityDiscovery.knownServices.map { observed.contains($0) ? UInt8(1) : UInt8(0) }
        let observedPayload = HuaweiTLV.encode([(0x02, Data(observedFlags))])
        let observedServices = try! HuaweiCapabilityDiscovery.parseSupportedServices(observedPayload)
        cases.append(FixtureCase(
            name: "supported-services-observed-27",
            source: "docs/data/capabilities.md observed 27-service bitmap",
            input: ["payloadHex": FixtureJSON.hex(observedPayload)],
            expected: [
                "services": FixtureJSON.sortedHex(observedServices),
                "count": observedServices.count,
                "observedIds": observed.map(Int.init),
            ]
        ))

        let shortPayload = HuaweiTLV.encode([(0x02, Data(repeating: 0, count: 27))])
        cases.append(FixtureCase(
            name: "supported-services-rejects-short-bitmap",
            source: "HuaweiCapabilityDiscovery.parseSupportedServices length guard",
            input: ["payloadHex": FixtureJSON.hex(shortPayload)],
            expected: ["error": FixtureErrorKind.fixture(
                fixtureAttempt { try HuaweiCapabilityDiscovery.parseSupportedServices(shortPayload) }.error!
            )]
        ))

        var nonBinary = Data(repeating: 0, count: HuaweiCapabilityDiscovery.knownServices.count)
        nonBinary[3] = 0x02
        let nonBinaryPayload = HuaweiTLV.encode([(0x02, nonBinary)])
        cases.append(FixtureCase(
            name: "supported-services-rejects-non-binary-bitmap",
            source: "HuaweiCapabilityDiscovery.parseSupportedServices flag guard",
            input: ["payloadHex": FixtureJSON.hex(nonBinaryPayload)],
            expected: ["error": FixtureErrorKind.fixture(
                fixtureAttempt { try HuaweiCapabilityDiscovery.parseSupportedServices(nonBinaryPayload) }.error!
            )]
        ))

        let requested: [UInt8] = [0x01, 0x1a]
        let commandRequest = try! HuaweiCapabilityDiscovery.supportedCommandsRequestPayload(for: requested)
        cases.append(FixtureCase(
            name: "supported-commands-request-01-and-1a",
            source: "HuaweiCapabilityDiscovery.supportedCommandsRequestPayload",
            input: ["services": requested.map(Int.init)],
            expected: ["payloadHex": FixtureJSON.hex(commandRequest)]
        ))

        let deviceConfigCommands = HuaweiCapabilityDiscovery.knownCommandsByService[0x01]!
        let accountCommands = HuaweiCapabilityDiscovery.knownCommandsByService[0x1a]!
        let commandContainer = HuaweiTLV.encode([
            (0x02, Data([0x01])),
            (0x04, Data(deviceConfigCommands.map { _ in UInt8(1) })),
            (0x02, Data([0x1a])),
            (0x04, Data(accountCommands.map { $0 == 0x05 || $0 == 0x06 ? UInt8(1) : UInt8(0) })),
        ])
        let commandPayload = HuaweiTLV.encode([(0x81, commandContainer)])
        let parsedCommands = try! HuaweiCapabilityDiscovery.parseSupportedCommands(
            commandPayload, requestedServices: requested
        )
        cases.append(FixtureCase(
            name: "supported-commands-response-01-and-1a",
            source: "AuthenticationAndAccountTests.testCapabilityDiscoveryParsesRequiredAccountCommandsAndExpandedBit",
            input: ["payloadHex": FixtureJSON.hex(commandPayload), "requestedServices": requested.map(Int.init)],
            expected: [
                "commandsByService": FixtureJSON.sortedCommands(parsedCommands),
                "commandIdsByService": [
                    "1": deviceConfigCommands.map(Int.init),
                    "26": accountCommands.map(Int.init),
                ],
            ]
        ))

        let missingAccountContainer = HuaweiTLV.encode([
            (0x02, Data([0x01])),
            (0x04, Data(deviceConfigCommands.map { _ in UInt8(1) })),
        ])
        let missingAccountPayload = HuaweiTLV.encode([(0x81, missingAccountContainer)])
        let missingAttempt = fixtureAttempt {
            try HuaweiCapabilityDiscovery.parseSupportedCommands(missingAccountPayload, requestedServices: requested)
        }
        cases.append(FixtureCase(
            name: "supported-commands-rejects-missing-requested-service",
            source: "AuthenticationAndAccountTests.testCapabilityDiscoveryRejectsUnadvertisedServiceAndMalformedBitmaps",
            input: ["payloadHex": FixtureJSON.hex(missingAccountPayload), "requestedServices": requested.map(Int.init)],
            expected: missingAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["commandsByService": [:]]
        ))

        let badBitmapContainer = HuaweiTLV.encode([
            (0x02, Data([0x1a])),
            (0x04, Data([0x01])),
        ])
        let badBitmapPayload = HuaweiTLV.encode([(0x81, badBitmapContainer)])
        let badBitmapAttempt = fixtureAttempt {
            try HuaweiCapabilityDiscovery.parseSupportedCommands(badBitmapPayload, requestedServices: [0x1a])
        }
        cases.append(FixtureCase(
            name: "supported-commands-rejects-short-bitmap",
            source: "HuaweiCapabilityDiscovery.parseSupportedCommands bitmap guard",
            input: ["payloadHex": FixtureJSON.hex(badBitmapPayload), "requestedServices": [0x1a]],
            expected: badBitmapAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["commandsByService": [:]]
        ))

        cases.append(FixtureCase(
            name: "expanded-capabilities-request",
            source: "HuaweiCapabilityDiscovery.expandCapabilitiesRequestPayload",
            input: [:],
            expected: ["payloadHex": FixtureJSON.hex(HuaweiCapabilityDiscovery.expandCapabilitiesRequestPayload())]
        ))

        var expandedBits = Data(repeating: 0, count: 30)
        let ids: [UInt16] = [29, 56, 106, 107, 122, 143, 199, 206, 235]
        for id in ids {
            expandedBits[Int(id) / 8] |= UInt8(1 << (Int(id) % 8))
        }
        let expandedPayload = HuaweiTLV.encode([(0x01, expandedBits)])
        let expanded = try! HuaweiCapabilityDiscovery.parseExpandedCapabilities(expandedPayload)
        cases.append(FixtureCase(
            name: "expanded-capabilities-bits",
            source: "HuaweiCapabilityDiscovery.parseExpandedCapabilities",
            input: ["payloadHex": FixtureJSON.hex(expandedPayload)],
            expected: ["ids": FixtureJSON.sortedBits(expanded), "count": expanded.count]
        ))

        let emptyExpanded = HuaweiTLV.encode([(0x01, Data())])
        let emptyExpandedAttempt = fixtureAttempt {
            try HuaweiCapabilityDiscovery.parseExpandedCapabilities(emptyExpanded)
        }
        cases.append(FixtureCase(
            name: "expanded-capabilities-rejects-empty",
            source: "HuaweiCapabilityDiscovery.parseExpandedCapabilities empty guard",
            input: ["payloadHex": FixtureJSON.hex(emptyExpanded)],
            expected: emptyExpandedAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["ids": []]
        ))

        let discovered = try! HuaweiCapabilityDiscovery.discover(
            servicePayload: observedPayload,
            commandPayload: commandPayload,
            expandedPayload: expandedPayload
        )
        cases.append(FixtureCase(
            name: "discover-observed-fit4-subset",
            source: "AuthenticationAndAccountTests.testCapabilityDiscoveryParsesRequiredAccountCommandsAndExpandedBit",
            input: [
                "servicePayloadHex": FixtureJSON.hex(observedPayload),
                "commandPayloadHex": FixtureJSON.hex(commandPayload),
                "expandedPayloadHex": FixtureJSON.hex(expandedPayload),
            ],
            expected: [
                "supportsExpandedCapabilities": discovered.supportsExpandedCapabilities,
                "supportsSameAccountPairing": discovered.accountCapabilities.supportsSameAccountPairing,
                "supportsDiffAccountPairingOptimization": discovered.accountCapabilities.supportsDiffAccountPairingOptimization,
                "supportsAccountJudgment": discovered.accountCapabilities.supportsAccountJudgment,
                "supportsAccountSwitch": discovered.accountCapabilities.supportsAccountSwitch,
                "services": FixtureJSON.sortedHex(discovered.accountCapabilities.supportedServices),
                "commandsByService": FixtureJSON.sortedCommands(discovered.accountCapabilities.supportedCommandsByService),
                "expandedIds": FixtureJSON.sortedBits(discovered.accountCapabilities.expandedCapabilityIDs),
            ]
        ))

        let noAccountServices = HuaweiTLV.encode([
            (0x02, Data(repeating: 0, count: HuaweiCapabilityDiscovery.knownServices.count)),
        ])
        let noAccountAttempt = fixtureAttempt {
            try HuaweiCapabilityDiscovery.discover(
                servicePayload: noAccountServices, commandPayload: Data(), expandedPayload: nil
            )
        }
        cases.append(FixtureCase(
            name: "discover-rejects-unadvertised-account-service",
            source: "AuthenticationAndAccountTests.testCapabilityDiscoveryRejectsUnadvertisedServiceAndMalformedBitmaps",
            input: ["servicePayloadHex": FixtureJSON.hex(noAccountServices),
                    "commandPayloadHex": "", "expandedPayloadHex": ""],
            expected: noAccountAttempt.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["services": []]
        ))

        return FixtureSuite(group: "codec", name: "capabilities", generatedBy: generatedBy, cases: cases)
    }

    private static func account() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CodecFixtures.swift"
        var cases: [FixtureCase] = []
        let pairingCapabilities = HuaweiAccountCapabilities(
            supportedServices: [0x1a],
            supportedCommandsByService: [0x1a: [0x05, 0x06]],
            expandedCapabilityIDs: []
        )
        let optimizationCapabilities = HuaweiAccountCapabilities(
            supportedServices: [0x1a],
            supportedCommandsByService: [0x1a: [0x05, 0x06]],
            expandedCapabilityIDs: [0x00ac]
        )

        let basic = try! HuaweiAccountCommand.requestPayload(accountID: "12345678901234567", capabilities: pairingCapabilities)
        cases.append(FixtureCase(
            name: "request-20-digit-without-optimization",
            source: "AuthenticationAndAccountTests.testExtendedAccountCommandPreservesTwentyDigitHuaweiID",
            input: ["accountID": "12345678901234567", "supportsDiffAccountPairingOptimization": false],
            expected: ["payloadHex": FixtureJSON.hex(basic), "fields": FixtureJSON.fields(try! HuaweiTLV.parse(basic))]
        ))

        let optimized = try! HuaweiAccountCommand.requestPayload(accountID: "12345678901234567", capabilities: optimizationCapabilities)
        cases.append(FixtureCase(
            name: "request-with-diff-account-optimization",
            source: "AuthenticationAndAccountTests.testExtendedAccountCommandUsesSameAccountAndCapabilityGatedOptimization",
            input: ["accountID": "12345678901234567", "supportsDiffAccountPairingOptimization": true],
            expected: ["payloadHex": FixtureJSON.hex(optimized), "fields": FixtureJSON.fields(try! HuaweiTLV.parse(optimized))]
        ))

        let longID = "12345678901234567890"
        let longPayload = try! HuaweiAccountCommand.requestPayload(accountID: longID, capabilities: pairingCapabilities)
        cases.append(FixtureCase(
            name: "request-preserves-twenty-digit-id",
            source: "AuthenticationAndAccountTests.testExtendedAccountCommandPreservesTwentyDigitHuaweiID",
            input: ["accountID": longID, "supportsDiffAccountPairingOptimization": false],
            expected: ["payloadHex": FixtureJSON.hex(longPayload),
                       "accountIDHex": FixtureJSON.hex(Data(longID.utf8))]
        ))

        let invalid = fixtureAttempt {
            try HuaweiAccountCommand.requestPayload(accountID: "account-id", capabilities: pairingCapabilities)
        }
        cases.append(FixtureCase(
            name: "request-rejects-invalid-account-id",
            source: "AuthenticationAndAccountTests.testExtendedAccountCommandRequiresBothCommandsAndValidID",
            input: ["accountID": "account-id", "supportsDiffAccountPairingOptimization": false],
            expected: invalid.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["payloadHex": ""]
        ))

        let unsupported = fixtureAttempt {
            try HuaweiAccountCommand.requestPayload(
                accountID: "12345678901234567",
                capabilities: HuaweiAccountCapabilities(
                    supportedServices: [0x1a], supportedCommandsByService: [0x1a: [0x05]], expandedCapabilityIDs: []
                )
            )
        }
        cases.append(FixtureCase(
            name: "request-rejects-missing-account-switch-command",
            source: "AuthenticationAndAccountTests.testExtendedAccountCommandRequiresBothCommandsAndValidID",
            input: ["accountID": "12345678901234567", "supportsDiffAccountPairingOptimization": false],
            expected: unsupported.error.map { ["error": FixtureErrorKind.fixture($0)] } ?? ["payloadHex": ""]
        ))

        let assessment = try! HuaweiAccountCommand.assessResponse(Data())
        cases.append(FixtureCase(
            name: "response-is-unclassified",
            source: "AuthenticationAndAccountTests.testAccountResponseIsNotMistakenForPositiveAcceptance",
            input: ["payloadHex": ""],
            expected: ["assessment": assessment == .receivedButUnclassified ? "receivedButUnclassified" : "unknown"]
        ))
        return FixtureSuite(group: "codec", name: "account", generatedBy: generatedBy, cases: cases)
    }

    private static func deviceInfo() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CodecFixtures.swift"
        var cases: [FixtureCase] = []

        func run(
            name: String,
            source: String,
            responses: [String: Data],
            capabilities: HuaweiCapabilities? = nil
        ) -> FixtureCase {
            let channel = try! makeFixtureChannel(responder: responder(responses))
            let attempt: (Any?, Error?)
            if let capabilities {
                attempt = fixtureAttempt {
                    HuaweiDeviceReader.read(using: channel.channel, capabilities: capabilities)
                }
            } else {
                attempt = fixtureAttempt {
                    if name.contains("battery") {
                        return try HuaweiDeviceReader.battery(using: channel.channel)
                    }
                    if name.contains("setting") {
                        return try HuaweiDeviceReader.settingRelated(using: channel.channel)
                    }
                    if name.contains("wear") {
                        return try HuaweiDeviceReader.wearStatus(using: channel.channel)
                    }
                    if name.contains("connect") {
                        return try HuaweiDeviceReader.connectStatus(using: channel.channel)
                    }
                    return try HuaweiDeviceReader.productInformation(using: channel.channel)
                }
            }
            var expected: [String: Any] = [:]
            if let value = attempt.0 {
                if let dictionary = value as? [String: Any] {
                    expected["output"] = dictionary
                } else if let array = value as? [[String: Any]] {
                    expected["output"] = array
                } else {
                    expected["output"] = String(describing: value)
                }
            } else if let error = attempt.1 {
                expected["error"] = FixtureErrorKind.fixture(error)
            }
            return FixtureCase(
                name: name,
                source: source,
                input: ["responses": responses.mapValues(FixtureJSON.hex)],
                expected: expected
            )
        }

        cases.append(run(
            name: "product-information",
            source: "HuaweiDeviceReader.productInformation; docs/data/device.md",
            responses: ["1/7": HuaweiTLV.encode([
                (0x03, Data("HW-FIT4-A".utf8)),
                (0x07, Data("1.0.0.1".utf8)),
                (0x09, Data("SYNTHETIC0001".utf8)),
                (0x0a, Data("Watch Fit 4 ".utf8)),
                (0x0f, Data("com.huawei.health".utf8)),
                (0x11, Data("Synthetic Watch".utf8)),
                (0x14, Data([0x00, 0x01])),
                (0x27, Data([0x02, 0x00])),
            ])]
        ))
        cases.append(run(
            name: "product-information-error-186aa",
            source: "docs/data/device.md Fit 4 error 0x000186AA",
            responses: ["1/7": HuaweiTLV.encode([(0x7f, Data([0x00, 0x01, 0x86, 0xaa]))])]
        ))
        cases.append(run(
            name: "battery",
            source: "HuaweiDeviceReader.battery; docs/data/device.md",
            responses: ["1/8": HuaweiTLV.encode([
                (0x01, Data([87])),
                (0x02, Data([87, 50])),
                (0x03, Data([00, 01])),
            ])]
        ))
        cases.append(run(
            name: "setting-related",
            source: "HuaweiDeviceReader.settingRelated; docs/data/device.md",
            responses: ["1/31": HuaweiTLV.encode([
                (0x02, Data([0x0e])),
                (0x03, Data("2.0.0.1".utf8)),
            ])]
        ))
        cases.append(run(
            name: "wear-status",
            source: "HuaweiDeviceReader.wearStatus; docs/data/device.md",
            responses: ["1/61": HuaweiTLV.encode([(0x01, Data([0x00])), (0x02, Data([0x01, 0x02]))])]
        ))
        cases.append(run(
            name: "connect-status",
            source: "HuaweiDeviceReader.connectStatus; docs/data/device.md",
            responses: ["1/53": HuaweiTLV.encode([(0x01, Data([0x01]))])]
        ))

        let fullResponses: [String: Data] = [
            "1/7": HuaweiTLV.encode([(0x07, Data("1.0.0.1".utf8)), (0x0a, Data("Watch Fit 4".utf8))]),
            "1/8": HuaweiTLV.encode([(0x01, Data([87]))]),
            "1/31": HuaweiTLV.encode([(0x02, Data([0x0e]))]),
            "1/61": HuaweiTLV.encode([(0x01, Data([0x01]))]),
            "1/53": HuaweiTLV.encode([(0x01, Data([0x00]))]),
        ]
        let fullCapabilities = HuaweiCapabilities(
            supportedServices: [0x01],
            supportedCommandsByService: [0x01: [0x07, 0x08, 0x31, 0x3d, 0x35]],
            expandedCapabilityIDs: []
        )
        cases.append(run(
            name: "read-all-supported-device-config",
            source: "HuaweiDeviceReader.read; docs/data/device.md",
            responses: fullResponses,
            capabilities: fullCapabilities
        ))
        return FixtureSuite(group: "codec", name: "device-info", generatedBy: generatedBy, cases: cases)
    }

    private static func error7F() -> FixtureSuite {
        let generatedBy = "macos/Tests/HuaweiFitCLITests/FixtureExport/CodecFixtures.swift"
        var cases: [FixtureCase] = []

        func checkCase(_ name: String, code: UInt32?, request: String) -> FixtureCase {
            let payload = code.map { HuaweiTLV.encode([(0x7f, FixtureJSON.be(Int($0), width: 4))]) } ?? Data()
            let attempt = fixtureAttempt { try HuaweiDataEncoding.checkError(try HuaweiTLV.parse(payload), request: request) }
            var expected: [String: Any] = ["threw": attempt.1 != nil]
            if let error = attempt.1 {
                expected["error"] = FixtureErrorKind.fixture(error)
                expected["code"] = Int(code ?? 0)
                expected["request"] = request
            }
            return FixtureCase(
                name: name,
                source: "HuaweiDataEncoding.checkError; docs/data/capabilities.md unified result tag",
                input: ["payloadHex": FixtureJSON.hex(payload), "request": request],
                expected: expected
            )
        }

        cases.append(checkCase("ok-100000", code: 100_000, request: "07/03"))
        cases.append(checkCase("error-186aa-product-info", code: 0x0001_86aa, request: "01/07"))
        cases.append(checkCase("error-1e079-no-workouts", code: 0x0001_e079, request: "17/07"))
        cases.append(checkCase("absent-tag-is-not-an-error", code: nil, request: "07/03"))

        let countResponse = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x02, FixtureJSON.be(3, width: 2)),
        ]))])
        let countChannel = try! makeFixtureChannel(responder: responder(["23/7": countResponse]))
        let countValue = try! HuaweiWorkoutReader.count(
            using: countChannel.channel,
            since: Date(timeIntervalSince1970: 1_700_000_000),
            until: Date(timeIntervalSince1970: 1_700_003_600)
        )
        cases.append(FixtureCase(
            name: "workout-count-ok",
            source: "HuaweiWorkoutReader.count",
            input: ["responses": ["23/7": FixtureJSON.hex(countResponse)]],
            expected: ["count": countValue]
        ))

        let noWorkouts = HuaweiTLV.encode([(0x7f, Data([0x00, 0x01, 0xe0, 0x79]))])
        let noWorkoutChannel = try! makeFixtureChannel(responder: responder(["23/7": noWorkouts]))
        let noWorkoutValue = try! HuaweiWorkoutReader.count(
            using: noWorkoutChannel.channel,
            since: Date(timeIntervalSince1970: 1_700_000_000),
            until: Date(timeIntervalSince1970: 1_700_003_600)
        )
        cases.append(FixtureCase(
            name: "workout-count-1e079-is-empty",
            source: "HuaweiWorkoutReader.count; docs/data/workouts.md",
            input: ["responses": ["23/7": FixtureJSON.hex(noWorkouts)]],
            expected: ["count": noWorkoutValue]
        ))
        return FixtureSuite(group: "codec", name: "error-7f", generatedBy: generatedBy, cases: cases)
    }

    private static func responder(_ responses: [String: Data]) -> (HuaweiMessage) throws -> [HuaweiMessage] {
        { message in
            let key = "\(message.serviceID)/\(message.commandID)"
            guard let payload = responses[key] else { return [] }
            return [HuaweiMessage(serviceID: message.serviceID, commandID: message.commandID,
                                  payload: payload, wireData: Data())]
        }
    }
}

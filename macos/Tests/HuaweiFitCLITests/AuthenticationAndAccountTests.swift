import Foundation
import XCTest
@testable import HuaweiFitCLI
@testable import HuaweiWatchCore
@testable import HuaweiWatchData
@testable import HuaweiWatchMacBT

final class AuthenticationAndAccountTests: XCTestCase {
    private let serverNonce = Data(0..<16)
    private let clientNonce = Data(16..<32)

    func testTLVEncodingRoundTripsStringBinaryAndEmptyFields() throws {
        let encoded = HuaweiTLV.encode([
            (0x01, HuaweiTLV.encodeString("12345678901234567")),
            (0x02, Data([0xaa, 0xbb])),
            (0x03, Data()),
        ])
        let decoded = try HuaweiTLV.parse(encoded)
        XCTAssertEqual(decoded.firstValue(for: 0x01), Data("12345678901234567".utf8))
        XCTAssertEqual(decoded.firstValue(for: 0x02), Data([0xaa, 0xbb]))
        XCTAssertEqual(decoded.firstValue(for: 0x03), Data())
    }

    func testGenericFrameEncoderRoundTripsUnfragmentedMessage() throws {
        let frames = try HuaweiFrameEncoder.encode(serviceID: 0x1a, commandID: 0x05, payload: Data([0x01, 0x00]))
        XCTAssertEqual(frames.count, 1)
        var decoder = HuaweiFrameDecoder()
        let messages = try decoder.append(frames[0])
        XCTAssertEqual(messages.count, 1)
        XCTAssertEqual(messages[0].serviceID, 0x1a)
        XCTAssertEqual(messages[0].commandID, 0x05)
        XCTAssertEqual(messages[0].payload, Data([0x01, 0x00]))
    }

    func testGenericEncoderKeepsExistingLinkParametersWireBytes() throws {
        let payload = HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04])
        let encoded = try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: 0x01, payload: payload)
        XCTAssertEqual(encoded, [HuaweiLinkParameters.request()])
    }

    func testGenericFrameEncoderFragmentsAndDecoderReassemblesMessage() throws {
        let payload = Data(0..<8)
        let frames = try HuaweiFrameEncoder.encode(serviceID: 0x01, commandID: 0x13, payload: payload, sliceSize: 4)
        XCTAssertEqual(frames.count, 3)
        var decoder = HuaweiFrameDecoder()
        let messages = try decoder.append(frames.reduce(into: Data()) { $0.append($1) })
        XCTAssertEqual(messages.count, 1)
        XCTAssertEqual(messages[0].payload, payload)
    }

    func testExtendedAccountCommandUsesSameAccountAndCapabilityGatedOptimization() throws {
        let capabilities = HuaweiAccountCapabilities(
            supportedServices: [0x1a],
            supportedCommandsByService: [0x1a: [0x05, 0x06]],
            expandedCapabilityIDs: [0x00ac]
        )
        let payload = try HuaweiAccountCommand.requestPayload(accountID: "12345678901234567", capabilities: capabilities)
        let tlv = try HuaweiTLV.parse(payload)
        XCTAssertEqual(tlv.firstValue(for: 0x01), Data("12345678901234567".utf8))
        XCTAssertEqual(tlv.firstValue(for: 0x03), Data([0x01]))
        XCTAssertNil(tlv.firstValue(for: 0x02))
    }

    func testExtendedAccountCommandPreservesTwentyDigitHuaweiID() throws {
        let accountID = "12345678901234567890"
        let capabilities = HuaweiAccountCapabilities(
            supportedServices: [0x1a],
            supportedCommandsByService: [0x1a: [0x05, 0x06]],
            expandedCapabilityIDs: []
        )
        let payload = try HuaweiAccountCommand.requestPayload(accountID: accountID, capabilities: capabilities)
        let tlv = try HuaweiTLV.parse(payload)
        XCTAssertEqual(tlv.firstValue(for: 0x01), Data(accountID.utf8))
        XCTAssertEqual(String(data: tlv.firstValue(for: 0x01)!, encoding: .utf8), accountID)
    }

    func testExtendedAccountCommandOmitsUnadvertisedOptimization() throws {
        let capabilities = HuaweiAccountCapabilities(
            supportedServices: [0x1a],
            supportedCommandsByService: [0x1a: [0x05, 0x06]],
            expandedCapabilityIDs: []
        )
        let payload = try HuaweiAccountCommand.requestPayload(accountID: "12345678901234567", capabilities: capabilities)
        let tlv = try HuaweiTLV.parse(payload)
        XCTAssertNil(tlv.firstValue(for: 0x03))
    }

    func testExtendedAccountCommandRequiresBothCommandsAndValidID() {
        XCTAssertThrowsError(try HuaweiAccountCommand.requestPayload(
            accountID: "12345678901234567",
            capabilities: HuaweiAccountCapabilities(
                supportedServices: [0x1a],
                supportedCommandsByService: [0x1a: [0x05]],
                expandedCapabilityIDs: []
            )
        ))
        XCTAssertThrowsError(try HuaweiAccountCommand.requestPayload(
            accountID: "account-id",
            capabilities: HuaweiAccountCapabilities(
                supportedServices: [0x1a],
                supportedCommandsByService: [0x1a: [0x05, 0x06]],
                expandedCapabilityIDs: []
            )
        ))
        XCTAssertThrowsError(try HuaweiAccountCommand.requestPayload(
            accountID: "12345678901234567",
            capabilities: HuaweiAccountCapabilities(
                supportedServices: [],
                supportedCommandsByService: [0x1a: [0x05, 0x06]],
                expandedCapabilityIDs: []
            )
        ))
    }

    func testAccountIDMaskingNeverReturnsTheFullID() {
        let seventeenDigits = "12345678901234567"
        let twentyDigits = "12345678901234567890"
        XCTAssertTrue(HuaweiAccountID.isValid(seventeenDigits))
        XCTAssertTrue(HuaweiAccountID.isValid(twentyDigits))
        XCTAssertFalse(HuaweiAccountID.isValid(""))
        XCTAssertFalse(HuaweiAccountID.isValid("1234x"))
        XCTAssertFalse(HuaweiAccountID.isValid(String(repeating: "1", count: HuaweiAccountID.maximumLength + 1)))
        XCTAssertEqual(HuaweiAccountID.masked(seventeenDigits), "•••••••••••••4567")
        XCTAssertEqual(HuaweiAccountID.masked(twentyDigits), "••••••••••••••••7890")
        XCTAssertEqual(HuaweiAccountID.masked("1234"), "••••")
    }

    func testClientIdentityMatchesGadgetbridgeWireRepresentations() throws {
        let identity = try HuaweiClientIdentity.make(addressSuffix: Data([0x12, 0xab, 0xff]), androidIDBytes: Data(0..<16))
        XCTAssertEqual(identity.syntheticAddress, "FF:FF:FF:12:AB:FF")
        XCTAssertEqual(identity.serial, "12ABFF")
        XCTAssertEqual(identity.androidID, "000102030405060708090A0B0C0D0E0F")
        XCTAssertEqual(identity.securityNegotiationUUID, Data(identity.androidID.utf8))
        XCTAssertEqual(identity.bondAddress, Data("FF:FF:FF:12:AB:FF".utf8))
        XCTAssertEqual(identity.bondSerial, Data("12ABFF".utf8))
        XCTAssertNoThrow(try identity.validate())
    }

    func testAccountResponseIsNotMistakenForPositiveAcceptance() throws {
        XCTAssertEqual(try HuaweiAccountCommand.assessResponse(Data()), .receivedButUnclassified)
    }

    func testCapabilityDiscoveryParsesRequiredAccountCommandsAndExpandedBit() throws {
        let serviceFlags = HuaweiCapabilityDiscovery.knownServices.map { $0 == 0x1a ? UInt8(1) : UInt8(0) }
        let servicePayload = HuaweiTLV.encode([(0x02, Data(serviceFlags))])

        let deviceConfigCommands = HuaweiCapabilityDiscovery.knownCommandsByService[0x01]!
        let deviceConfigFlags = deviceConfigCommands.map { $0 == 0x37 ? UInt8(1) : UInt8(0) }
        let accountCommands = HuaweiCapabilityDiscovery.knownCommandsByService[0x1a]!
        let accountFlags = accountCommands.map { $0 == 0x05 || $0 == 0x06 ? UInt8(1) : UInt8(0) }
        let commandContainer = HuaweiTLV.encode([
            (0x02, Data([0x01])),
            (0x04, Data(deviceConfigFlags)),
            (0x02, Data([0x1a])),
            (0x04, Data(accountFlags)),
        ])
        let commandPayload = HuaweiTLV.encode([(0x81, commandContainer)])
        var expandedBits = Data(repeating: 0, count: 22)
        expandedBits[0xac / 8] |= UInt8(1 << (0xac % 8))
        let expandedPayload = HuaweiTLV.encode([(0x01, expandedBits)])

        let discovered = try HuaweiCapabilityDiscovery.discover(
            servicePayload: servicePayload,
            commandPayload: commandPayload,
            expandedPayload: expandedPayload
        )

        XCTAssertTrue(discovered.accountCapabilities.supportsSameAccountPairing)
        XCTAssertTrue(discovered.accountCapabilities.supportsDiffAccountPairingOptimization)
        XCTAssertTrue(discovered.supportsExpandedCapabilities)
    }

    func testCapabilityDiscoveryRejectsUnadvertisedServiceAndMalformedBitmaps() throws {
        let noAccountService = HuaweiTLV.encode([(0x02, Data(repeating: 0, count: HuaweiCapabilityDiscovery.knownServices.count))])
        XCTAssertFalse(try HuaweiCapabilityDiscovery.parseSupportedServices(noAccountService).contains(0x1a))
        XCTAssertThrowsError(try HuaweiCapabilityDiscovery.discover(
            servicePayload: noAccountService,
            commandPayload: Data(),
            expandedPayload: nil
        )) { error in
            XCTAssertEqual(error as? HuaweiCapabilityError, .serviceNotAdvertised(0x1a))
        }

        let malformedContainer = HuaweiTLV.encode([(0x81, HuaweiTLV.encode([
            (0x02, Data([0x1a])),
            (0x04, Data([0x01])),
        ]))])
        XCTAssertThrowsError(try HuaweiCapabilityDiscovery.parseSupportedCommands(malformedContainer, requestedServices: [0x1a]))
    }

    func testSecurityNegotiationPacketAndResponseParsing() throws {
        let payload = HuaweiSecurityNegotiation.requestPayload(
            authMode: 0x02,
            deviceUUID: Data([0xaa, 0xbb]),
            phoneModel: "Mac",
            encryptionMethod: 0x01
        )
        let tlv = try HuaweiTLV.parse(payload)
        XCTAssertEqual(tlv.values.map(\.tag), [0x01, 0x02, 0x05, 0x03, 0x04, 0x0d])
        XCTAssertEqual(tlv.firstValue(for: 0x01), Data([0x02]))
        XCTAssertEqual(tlv.firstValue(for: 0x02), Data([0x01]))
        XCTAssertEqual(tlv.firstValue(for: 0x0d), Data([0x01]))

        let response = HuaweiTLV.encode([
            (0x01, Data([0x04])),
            (0x02, Data([0x05])),
            (0x03, Data([0x10, 0x20])),
        ])
        let parsed = try HuaweiSecurityNegotiation.parseResponse(response)
        XCTAssertEqual(parsed.negotiatedAuthType, 0x01)
        XCTAssertEqual(parsed.responseNonce, Data([0x10, 0x20]))
        XCTAssertEqual(try HuaweiAuthenticationPathSelector.select(deviceSupportType: 0x02, negotiatedAuthType: 0x02), .hiChainLite)
        XCTAssertEqual(try HuaweiAuthenticationPathSelector.select(deviceSupportType: 0x00, negotiatedAuthType: nil), .legacy)
        XCTAssertThrowsError(try HuaweiAuthenticationPathSelector.select(deviceSupportType: 0x02, negotiatedAuthType: 0x07))
    }

    func testSecurityNegotiationRejectsDuplicateKnownFields() {
        let duplicateAuthType = HuaweiTLV.encode([(0x02, Data([0x01])), (0x02, Data([0x02]))])
        XCTAssertThrowsError(try HuaweiSecurityNegotiation.parseResponse(duplicateAuthType))
    }

    func testLegacyAuthenticationChallengeMatchesReferenceDigestAndVerifiesResponse() throws {
        let exchange = try HuaweiLegacyAuthentication.makeExchange(
            parameters: linkParameters(authVersion: 0x01),
            authMode: 0x00,
            authAlgorithm: 0x00,
            secretKey: nil,
            clientNonce: clientNonce
        )
        let request = try HuaweiTLV.parse(exchange.requestPayload)
        XCTAssertEqual(
            request.firstValue(for: 0x01),
            Data(hex: "1D9205858F993A450C15F861245DAADAD5D280F15CB4B9BBD9815F1CB11D2FEA")
        )
        XCTAssertEqual(request.firstValue(for: 0x02), Data([0x00, 0x01]) + clientNonce)
        XCTAssertEqual(exchange.firstKey.count, 16)

        try exchange.verify(responsePayload: HuaweiTLV.encode([(
            0x01,
            Data(hex: "412183C1F4476EEC900632BBE47A635B5B53636239AE5EB3665B812613362C28")
        )]))
        XCTAssertThrowsError(try exchange.verify(responsePayload: HuaweiTLV.encode([
            (0x01, Data(hex: "412183C1F4476EEC900632BBE47A635B5B53636239AE5EB3665B812613362C28")),
            (0x01, Data(hex: "412183C1F4476EEC900632BBE47A635B5B53636239AE5EB3665B812613362C28")),
        ])))
        XCTAssertThrowsError(try exchange.verify(responsePayload: HuaweiTLV.encode([(0x01, Data(repeating: 0, count: 32))])))
    }

    func testHiChainLitePBKDFChallengeMatchesReferenceVector() throws {
        let key = Data(0..<16)
        let exchange = try HuaweiLegacyAuthentication.makeExchange(
            parameters: linkParameters(authVersion: 0x01),
            authMode: 0x02,
            authAlgorithm: 0x01,
            secretKey: key,
            clientNonce: clientNonce
        )
        let request = try HuaweiTLV.parse(exchange.requestPayload)
        XCTAssertEqual(
            request.firstValue(for: 0x01),
            Data(hex: "B1DFBEED123B100C216F95400E49A7E0EBEA448EA11AA523E928FF7814F05ED5")
        )
        XCTAssertEqual(exchange.firstKey, Data(hex: "4F0AC2A4B55FCC2429C51045D5B8A84D"))
        XCTAssertEqual(request.firstValue(for: 0x03), Data([0x01]))
    }

    func testHiChainLiteVersionTwoRequiresAndUsesSixteenByteCredential() throws {
        let key = Data(0..<16)
        let exchange = try HuaweiLegacyAuthentication.makeExchange(
            parameters: linkParameters(authVersion: 0x02),
            authMode: 0x02,
            authAlgorithm: 0x00,
            secretKey: key,
            clientNonce: clientNonce
        )
        let request = try HuaweiTLV.parse(exchange.requestPayload)
        XCTAssertEqual(
            request.firstValue(for: 0x01),
            Data(hex: "7FE3FFCBDDC52C793807548E45A1076BC234CB53DEA72F03B65D405812B28EF4")
        )
        XCTAssertEqual(exchange.firstKey, key)
        XCTAssertThrowsError(try HuaweiLegacyAuthentication.makeExchange(
            parameters: linkParameters(authVersion: 0x02),
            authMode: 0x02,
            authAlgorithm: 0,
            secretKey: Data([0x01]),
            clientNonce: clientNonce
        ))
    }

    private func linkParameters(authVersion: UInt8) -> HuaweiLinkParametersValue {
        HuaweiLinkParametersValue(
            protocolVersion: 2,
            sliceSize: 244,
            mtu: 20,
            interval: 0,
            authVersion: authVersion,
            serverNonce: serverNonce,
            deviceSupportType: 0,
            authenticationAlgorithm: 0,
            bondState: 0,
            encryptionMethod: 0
        )
    }
}

private extension Data {
    init(hex: String) {
        let bytes = stride(from: 0, to: hex.count, by: 2).map { index -> UInt8 in
            let start = hex.index(hex.startIndex, offsetBy: index)
            let end = hex.index(start, offsetBy: 2)
            return UInt8(hex[start..<end], radix: 16)!
        }
        self.init(bytes)
    }
}

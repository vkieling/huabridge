import Foundation

enum HuaweiPairingStage: String, Equatable {
    case connected
    case linkParameters
    case deviceStatus
    case negotiation
    case authenticating
    case authenticated
    case capabilities
    case accountSubmitted
    case verification
    case disconnected
}

enum HuaweiPairingIntent: Equatable {
    case firstBind
    case reconnect
    /// Classic HiChain only: op 1 already issued an authToken (saved as pending) but the op-2
    /// bind was interrupted. Resume with op 2 using that token — Gadgetbridge's ordinary
    /// non-first connection — and promote only after its peer proofs verify. No PIN, no new op 1.
    case resumeBind
}

enum HuaweiLegacyBondPolicy: Equatable {
    case required
    case notRequired
}

enum HuaweiPairingCoordinatorError: Error, LocalizedError, Equatable {
    case invalidTransition(from: HuaweiPairingStage, to: HuaweiPairingStage)
    case explicitConsentRequired
    case authenticationRequired
    case accountSubmissionNotReady
    case bondRequiredForReconnect
    case bondStatusDoesNotMatchIntent

    var errorDescription: String? {
        switch self {
        case .invalidTransition(let from, let to):
            return "Invalid Huawei pairing state transition: \(from.rawValue) → \(to.rawValue)."
        case .explicitConsentRequired: return "Explicit same-account pairing consent is required before sending the account command."
        case .authenticationRequired: return "Huawei authentication must complete before capability discovery."
        case .accountSubmissionNotReady: return "Required account-pairing capabilities have not been verified."
        case .bondRequiredForReconnect: return "The watch did not report an existing bond; reconnect will not initiate a new bond."
        case .bondStatusDoesNotMatchIntent: return "The watch reports an existing bond but no verified local credential is available; bind stopped."
        }
    }
}

struct HuaweiPairingStateMachine: Equatable {
    private(set) var stage: HuaweiPairingStage = .connected
    private(set) var history: [HuaweiPairingStage] = [.connected]

    mutating func advance(to next: HuaweiPairingStage) throws {
        let allowed: [HuaweiPairingStage: Set<HuaweiPairingStage>] = [
            .connected: [.linkParameters],
            .linkParameters: [.deviceStatus],
            .deviceStatus: [.negotiation, .authenticating],
            .negotiation: [.authenticating],
            .authenticating: [.authenticated],
            .authenticated: [.capabilities],
            .capabilities: [.accountSubmitted],
            .accountSubmitted: [.verification, .disconnected],
            .verification: [.disconnected],
            .disconnected: [],
        ]
        guard allowed[stage, default: []].contains(next) else {
            throw HuaweiPairingCoordinatorError.invalidTransition(from: stage, to: next)
        }
        stage = next
        history.append(next)
    }

    mutating func disconnectAfterFailure() {
        guard stage != .disconnected else { return }
        stage = .disconnected
        history.append(.disconnected)
    }
}

struct HuaweiAccountSubmissionReport: Equatable {
    let assessment: HuaweiAccountResponseAssessment
    let stage: HuaweiPairingStage
}

struct HuaweiAuthenticatedConnection {
    let authenticationPath: HuaweiAuthenticationPath
    let supportType: UInt8
    let authenticationMode: UInt8
    let authenticationVersion: UInt8
    let encryptionMethod: UInt8
    let transactionKey: Data
    let encryptionCounter: UInt32

    func makeEncryptedSession(
        wire: HuaweiCommandSession,
        random: @escaping (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) }
    ) throws -> HuaweiEncryptedCommandSession {
        try HuaweiEncryptedCommandSession(
            wire: wire,
            key: transactionKey,
            encryptionMethod: encryptionMethod,
            supportType: supportType,
            initialCounter: encryptionCounter,
            random: random
        )
    }
}

enum HuaweiAuthenticationCoordinator {
    /// Runs the negotiated authentication branch only after explicit pairing/reconnect consent.
    /// It deliberately has no CLI entry point until Fit 4 parameters and branch evidence are known.
    static func authenticate(
        using session: HuaweiCommandSession,
        state: inout HuaweiPairingStateMachine,
        intent: HuaweiPairingIntent,
        accountID: String,
        deviceAddress: String,
        clientIdentity: HuaweiClientIdentity,
        credentials: HuaweiCredentialLifecycle,
        explicitConsent: Bool,
        deviceStatusRequired: Bool,
        legacyBondPolicy: HuaweiLegacyBondPolicy,
        phoneModel: String,
        requestID: () throws -> UInt64,
        clientNonce: Data? = nil,
        random: @escaping (Int) throws -> Data = { try HuaweiSecureRandom.bytes(count: $0) },
        overallDeadline: TimeInterval? = nil
    ) throws -> HuaweiAuthenticatedConnection {
        guard explicitConsent else { throw HuaweiPairingCoordinatorError.explicitConsentRequired }
        try clientIdentity.validate()

        do {
            let linkResponse = try session.request(
                serviceID: 0x01,
                commandID: 0x01,
                payload: HuaweiTLV.encodeEmptyTags([0x01, 0x02, 0x03, 0x04]),
                overallDeadline: overallDeadline
            )
            let parameters = try HuaweiLinkParameters.parseTyped(linkResponse.payload)
            guard let supportType = parameters.deviceSupportType else {
                throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing device support type")
            }
            guard [0x00, 0x01, 0x02, 0x03, 0x04].contains(supportType) else {
                throw HuaweiAuthenticationError.unsupportedMode(supportType)
            }
            guard let sliceSize = parameters.sliceSize, sliceSize > 0 else {
                throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing a positive slice size")
            }
            guard let algorithm = parameters.authenticationAlgorithm else {
                throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing authentication algorithm")
            }
            guard [0x01, 0x02, 0x03, 0x04].contains(parameters.authVersion) else {
                throw HuaweiAuthenticationError.unsupportedAuthenticationVersion(parameters.authVersion)
            }
            _ = try requiredEncryptionMethod(parameters)
            try session.setSliceSize(sliceSize)
            try state.advance(to: .linkParameters)

            if deviceStatusRequired {
                let status = try session.request(
                    serviceID: HuaweiAuthenticationExchanges.serviceID,
                    commandID: HuaweiAuthenticationExchanges.deviceStatusCommandID,
                    payload: HuaweiAuthenticationExchanges.deviceStatusRequestPayload(),
                    overallDeadline: overallDeadline
                )
                _ = try HuaweiAuthenticationExchanges.parseDeviceStatus(status.payload)
            }
            try state.advance(to: .deviceStatus)

            var path: HuaweiAuthenticationPath = .legacy
            var mode: UInt8 = 0x00
            if supportType != 0x00 {
                mode = supportType == 0x04 ? 0x04 : 0x02
                let negotiationResponse = try session.request(
                    serviceID: HuaweiSecurityNegotiation.serviceID,
                    commandID: HuaweiSecurityNegotiation.commandID,
                    payload: HuaweiSecurityNegotiation.requestPayload(
                        authMode: mode,
                        deviceUUID: clientIdentity.securityNegotiationUUID,
                        phoneModel: phoneModel,
                        encryptionMethod: parameters.encryptionMethod
                    ),
                    overallDeadline: overallDeadline
                )
                let negotiation = try HuaweiSecurityNegotiation.parseResponse(negotiationResponse.payload)
                path = try HuaweiAuthenticationPathSelector.select(
                    deviceSupportType: supportType,
                    negotiatedAuthType: negotiation.negotiatedAuthType
                )
                try state.advance(to: .negotiation)
            }

            let selectedMode = HuaweiStoredAuthenticationMode(
                path: path,
                supportType: supportType,
                authenticationMode: mode
            )
            switch intent {
            case .firstBind:
                guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                    throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
                }
                guard try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                    throw HuaweiCredentialLifecycleError.pendingCredentialExists
                }
            case .reconnect:
                guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) != nil else {
                    throw HuaweiAuthenticationError.missingSecretKey
                }
                guard let storedMode = try credentials.verifiedAuthenticationMode(
                    accountID: accountID,
                    deviceAddress: deviceAddress
                ) else {
                    throw HuaweiCredentialLifecycleError.authenticationModeUnavailable
                }
                guard storedMode == selectedMode else {
                    throw HuaweiCredentialLifecycleError.credentialModeMismatch
                }
            case .resumeBind:
                guard path == .hiChain else { throw HuaweiCredentialLifecycleError.pendingCredentialExists }
                guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                    throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
                }
                guard try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) != nil else {
                    throw HuaweiCredentialLifecycleError.noPendingCredential
                }
                guard try credentials.pendingAuthenticationMode(accountID: accountID, deviceAddress: deviceAddress) == selectedMode else {
                    throw HuaweiCredentialLifecycleError.credentialModeMismatch
                }
            }

            try state.advance(to: .authenticating)
            let connection: HuaweiAuthenticatedConnection
            switch path {
            case .legacy:
                guard supportType == 0x00 else {
                    throw HuaweiAuthenticationError.unsupportedMode(supportType)
                }
                connection = try authenticateLegacy(
                    session: session,
                    parameters: parameters,
                    algorithm: algorithm,
                    supportType: supportType,
                    identity: clientIdentity,
                    intent: intent,
                    accountID: accountID,
                    deviceAddress: deviceAddress,
                    credentials: credentials,
                    selectedMode: selectedMode,
                    bondPolicy: legacyBondPolicy,
                    clientNonce: clientNonce,
                    random: random,
                    overallDeadline: overallDeadline
                )
            case .hiChainLite:
                guard supportType != 0x04 else { throw HuaweiAuthenticationError.unsupportedMode(supportType) }
                connection = try authenticateHiChainLite(
                    session: session,
                    parameters: parameters,
                    algorithm: algorithm,
                    supportType: supportType,
                    identity: clientIdentity,
                    intent: intent,
                    accountID: accountID,
                    deviceAddress: deviceAddress,
                    credentials: credentials,
                    selectedMode: selectedMode,
                    clientNonce: clientNonce,
                    random: random,
                    overallDeadline: overallDeadline
                )
            case .hiChain:
                guard let encryptionMethod = parameters.encryptionMethod else {
                    throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing encryption method")
                }
                let pin: Data?
                if case .firstBind = intent {
                    guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                        throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
                    }
                    guard try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                        throw HuaweiCredentialLifecycleError.pendingCredentialExists
                    }
                    pin = try fetchPINCode(
                        session: session,
                        parameters: parameters,
                        overallDeadline: overallDeadline
                    )
                } else {
                    pin = nil
                }
                let transactionKey = try HuaweiHiChainClassicFlow.bindOrReconnect(
                    intent: intent,
                    pinCode: pin,
                    accountID: accountID,
                    deviceAddress: deviceAddress,
                    clientIdentity: clientIdentity,
                    credentials: credentials,
                    authenticationMode: selectedMode,
                    using: session,
                    explicitConsent: true,
                    requestID: requestID,
                    random: random,
                    overallDeadline: overallDeadline
                )
                connection = HuaweiAuthenticatedConnection(
                    authenticationPath: path,
                    supportType: supportType,
                    authenticationMode: mode,
                    authenticationVersion: parameters.authVersion,
                    encryptionMethod: encryptionMethod,
                    transactionKey: transactionKey,
                    encryptionCounter: 0
                )
            }
            try state.advance(to: .authenticated)
            return connection
        } catch {
            state.disconnectAfterFailure()
            session.close()
            throw error
        }
    }

    private static func authenticateLegacy(
        session: HuaweiCommandSession,
        parameters: HuaweiLinkParametersValue,
        algorithm: UInt8,
        supportType: UInt8,
        identity: HuaweiClientIdentity,
        intent: HuaweiPairingIntent,
        accountID: String,
        deviceAddress: String,
        credentials: HuaweiCredentialLifecycle,
        selectedMode: HuaweiStoredAuthenticationMode,
        bondPolicy: HuaweiLegacyBondPolicy,
        clientNonce: Data?,
        random: (Int) throws -> Data,
        overallDeadline: TimeInterval?
    ) throws -> HuaweiAuthenticatedConnection {
        let credential = try resolveCredential(
            intent: intent,
            accountID: accountID,
            deviceAddress: deviceAddress,
            credentials: credentials,
            authenticationMode: selectedMode,
            random: random
        )
        let exchange = try HuaweiLegacyAuthentication.makeExchange(
            parameters: parameters,
            authMode: 0x00,
            authAlgorithm: algorithm,
            secretKey: nil,
            clientNonce: clientNonce
        )
        let response = try session.request(
            serviceID: HuaweiLegacyAuthentication.serviceID,
            commandID: HuaweiLegacyAuthentication.commandID,
            payload: exchange.requestPayload,
            overallDeadline: overallDeadline
        )
        try exchange.verify(responsePayload: response.payload)
        var counter: UInt32 = 0
        if case .required = bondPolicy {
            let encryptionMethod = try requiredEncryptionMethod(parameters)
            let paramsResponse = try session.request(
                serviceID: 0x01,
                commandID: HuaweiAuthenticationExchanges.bondParametersCommandID,
                payload: try HuaweiAuthenticationExchanges.bondParametersRequestPayload(identity: identity),
                overallDeadline: overallDeadline
            )
            let bondParameters = try HuaweiAuthenticationExchanges.parseBondParameters(paramsResponse.payload)
            counter = bondParameters.encryptionCounter
            if bondParameters.requiresBondRequest(isHiChainLite: false) {
                guard case .firstBind = intent else {
                    throw HuaweiPairingCoordinatorError.bondRequiredForReconnect
                }
                let nextIV = try HuaweiTransactionCrypto.nextIV(
                    counter: bondParameters.encryptionCounter,
                    supportType: supportType,
                    random: random
                )
                let payload = try HuaweiAuthenticationExchanges.bondRequestPayload(
                    identity: identity,
                    credential: credential,
                    authenticationMode: 0x00,
                    authVersion: parameters.authVersion,
                    firstKey: exchange.firstKey,
                    encryptionMethod: encryptionMethod,
                    deviceBluetoothAddress: deviceAddress,
                    iv: nextIV.iv
                )
                let response = try session.request(
                    serviceID: 0x01,
                    commandID: HuaweiAuthenticationExchanges.bondCommandID,
                    payload: payload,
                    overallDeadline: overallDeadline
                )
                try HuaweiAuthenticationExchanges.parseBondResponse(response.payload)
                counter = nextIV.nextCounter
            } else if case .firstBind = intent {
                throw HuaweiPairingCoordinatorError.bondStatusDoesNotMatchIntent
            }
        }
        guard let encryptionMethod = parameters.encryptionMethod else {
            throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing encryption method")
        }
        return HuaweiAuthenticatedConnection(
            authenticationPath: .legacy,
            supportType: supportType,
            authenticationMode: 0x00,
            authenticationVersion: parameters.authVersion,
            encryptionMethod: encryptionMethod,
            transactionKey: credential,
            encryptionCounter: counter
        )
    }

    private static func authenticateHiChainLite(
        session: HuaweiCommandSession,
        parameters: HuaweiLinkParametersValue,
        algorithm: UInt8,
        supportType: UInt8,
        identity: HuaweiClientIdentity,
        intent: HuaweiPairingIntent,
        accountID: String,
        deviceAddress: String,
        credentials: HuaweiCredentialLifecycle,
        selectedMode: HuaweiStoredAuthenticationMode,
        clientNonce: Data?,
        random: (Int) throws -> Data,
        overallDeadline: TimeInterval?
    ) throws -> HuaweiAuthenticatedConnection {
        let credential = try resolveCredential(
            intent: intent,
            accountID: accountID,
            deviceAddress: deviceAddress,
            credentials: credentials,
            authenticationMode: selectedMode,
            random: random
        )
        let authSecret: Data
        if parameters.authVersion == 0x02 {
            authSecret = credential
        } else {
            authSecret = try fetchPINCode(session: session, parameters: parameters, overallDeadline: overallDeadline)
        }
        let exchange = try HuaweiLegacyAuthentication.makeExchange(
            parameters: parameters,
            authMode: 0x02,
            authAlgorithm: algorithm,
            secretKey: authSecret,
            clientNonce: clientNonce
        )
        let authResponse = try session.request(
            serviceID: HuaweiLegacyAuthentication.serviceID,
            commandID: HuaweiLegacyAuthentication.commandID,
            payload: exchange.requestPayload,
            overallDeadline: overallDeadline
        )
        try exchange.verify(responsePayload: authResponse.payload)

        guard let encryptionMethod = parameters.encryptionMethod else {
            throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing encryption method")
        }
        let bondParamsResponse = try session.request(
            serviceID: 0x01,
            commandID: HuaweiAuthenticationExchanges.bondParametersCommandID,
            payload: try HuaweiAuthenticationExchanges.bondParametersRequestPayload(identity: identity),
            overallDeadline: overallDeadline
        )
        let bondParameters = try HuaweiAuthenticationExchanges.parseBondParameters(bondParamsResponse.payload)
        guard bondParameters.requiresBondRequest(isHiChainLite: true) else {
            throw HuaweiAuthenticationExchangeError.unsupportedBondingStatus(bondParameters.status)
        }
        if case .firstBind = intent, bondParameters.status == 0x01 {
            throw HuaweiPairingCoordinatorError.bondStatusDoesNotMatchIntent
        }
        if case .reconnect = intent, bondParameters.status != 0x01 {
            throw HuaweiPairingCoordinatorError.bondRequiredForReconnect
        }

        let nextIV = try HuaweiTransactionCrypto.nextIV(
            counter: bondParameters.encryptionCounter,
            supportType: supportType,
            random: random
        )
        let bondPayload = try HuaweiAuthenticationExchanges.bondRequestPayload(
            identity: identity,
            credential: credential,
            authenticationMode: 0x02,
            authVersion: parameters.authVersion,
            firstKey: exchange.firstKey,
            encryptionMethod: encryptionMethod,
            deviceBluetoothAddress: deviceAddress,
            iv: nextIV.iv
        )
        let bondResponse = try session.request(
            serviceID: 0x01,
            commandID: HuaweiAuthenticationExchanges.bondCommandID,
            payload: bondPayload,
            overallDeadline: overallDeadline
        )
        try HuaweiAuthenticationExchanges.parseBondResponse(bondResponse.payload)
        return HuaweiAuthenticatedConnection(
            authenticationPath: .hiChainLite,
            supportType: supportType,
            authenticationMode: 0x02,
            authenticationVersion: parameters.authVersion,
            encryptionMethod: encryptionMethod,
            transactionKey: credential,
            encryptionCounter: nextIV.nextCounter
        )
    }

    private static func fetchPINCode(
        session: HuaweiCommandSession,
        parameters: HuaweiLinkParametersValue,
        overallDeadline: TimeInterval?
    ) throws -> Data {
        guard let encryptionMethod = parameters.encryptionMethod else {
            throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing encryption method")
        }
        let response = try session.request(
            serviceID: HuaweiAuthenticationExchanges.serviceID,
            commandID: HuaweiAuthenticationExchanges.pinCodeCommandID,
            payload: HuaweiAuthenticationExchanges.pinCodeRequestPayload(),
            overallDeadline: overallDeadline
        )
        return try HuaweiAuthenticationExchanges.parsePinCode(
            response.payload,
            authVersion: parameters.authVersion,
            encryptionMethod: encryptionMethod
        )
    }

    private static func requiredEncryptionMethod(_ parameters: HuaweiLinkParametersValue) throws -> UInt8 {
        guard let method = parameters.encryptionMethod else {
            throw HuaweiAuthenticationError.malformedResponse("link-parameters response is missing encryption method")
        }
        guard HuaweiEncryptionMethod(rawValue: method) != nil else {
            throw HuaweiTransactionCryptoError.unsupportedEncryptionMethod(method)
        }
        return method
    }

    private static func resolveCredential(
        intent: HuaweiPairingIntent,
        accountID: String,
        deviceAddress: String,
        credentials: HuaweiCredentialLifecycle,
        authenticationMode: HuaweiStoredAuthenticationMode,
        random: (Int) throws -> Data
    ) throws -> Data {
        switch intent {
        case .firstBind:
            guard try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                throw HuaweiCredentialLifecycleError.credentialAlreadyVerified
            }
            guard try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                throw HuaweiCredentialLifecycleError.pendingCredentialExists
            }
            let credential = try random(16)
            guard credential.count == 16 else { throw HuaweiAuthenticationExchangeError.invalidBondCredential }
            try credentials.beginRegistration(
                credential: credential,
                accountID: accountID,
                deviceAddress: deviceAddress,
                authenticationMode: authenticationMode
            )
            return credential
        case .reconnect:
            guard try credentials.pendingCredential(accountID: accountID, deviceAddress: deviceAddress) == nil else {
                throw HuaweiCredentialLifecycleError.pendingCredentialExists
            }
            guard let credential = try credentials.verifiedCredential(accountID: accountID, deviceAddress: deviceAddress) else {
                throw HuaweiAuthenticationError.missingSecretKey
            }
            guard credential.count == 16 else { throw HuaweiAuthenticationExchangeError.invalidBondCredential }
            return credential
        case .resumeBind:
            // Resuming is defined only for classic HiChain; legacy/Lite never leave a resumable token.
            throw HuaweiCredentialLifecycleError.pendingCredentialExists
        }
    }

}

/// Capability discovery and same-account submission after authentication. It has no settings,
/// sync, reset, account-switch, or fallback command. Account receipt remains unclassified.
enum HuaweiSameAccountPairingFlow {
    static func discoverCapabilities(
        using session: HuaweiEncryptedCommandSession,
        state: inout HuaweiPairingStateMachine,
        overallDeadline: TimeInterval? = nil
    ) throws -> HuaweiAccountCapabilities {
        guard state.stage == .authenticated else { throw HuaweiPairingCoordinatorError.authenticationRequired }

        do {
            let servicesResponse = try session.request(
                serviceID: 0x01,
                commandID: HuaweiCapabilityDiscovery.supportedServicesCommand,
                payload: HuaweiCapabilityDiscovery.supportedServicesRequestPayload(),
                encrypted: true,
                overallDeadline: overallDeadline
            )
            let services = try HuaweiCapabilityDiscovery.parseSupportedServices(servicesResponse.payload)
            guard services.contains(HuaweiAccountCommand.serviceID) else {
                throw HuaweiCapabilityError.serviceNotAdvertised(HuaweiAccountCommand.serviceID)
            }

            let requestedServices: [UInt8] = [0x01, HuaweiAccountCommand.serviceID]
            let commandResponse = try session.request(
                serviceID: 0x01,
                commandID: HuaweiCapabilityDiscovery.supportedCommandsCommand,
                payload: try HuaweiCapabilityDiscovery.supportedCommandsRequestPayload(for: requestedServices),
                encrypted: true,
                overallDeadline: overallDeadline
            )
            let commands = try HuaweiCapabilityDiscovery.parseSupportedCommands(
                commandResponse.payload,
                requestedServices: requestedServices
            )

            var expanded: Set<UInt16> = []
            if commands[0x01]?.contains(HuaweiCapabilityDiscovery.expandCapabilitiesCommand) == true {
                let expandedResponse = try session.request(
                    serviceID: 0x01,
                    commandID: HuaweiCapabilityDiscovery.expandCapabilitiesCommand,
                    payload: HuaweiCapabilityDiscovery.expandCapabilitiesRequestPayload(),
                    encrypted: true,
                    overallDeadline: overallDeadline
                )
                expanded = try HuaweiCapabilityDiscovery.parseExpandedCapabilities(expandedResponse.payload)
            }

            let capabilities = HuaweiAccountCapabilities(
                supportedServices: services,
                supportedCommandsByService: commands,
                expandedCapabilityIDs: expanded
            )
            try state.advance(to: .capabilities)
            return capabilities
        } catch {
            state.disconnectAfterFailure()
            session.close()
            throw error
        }
    }

    static func submitSameAccount(
        accountID: String,
        capabilities: HuaweiAccountCapabilities,
        using session: HuaweiEncryptedCommandSession,
        state: inout HuaweiPairingStateMachine,
        explicitConsent: Bool,
        overallDeadline: TimeInterval? = nil
    ) throws -> HuaweiAccountSubmissionReport {
        guard state.stage == .capabilities else { throw HuaweiPairingCoordinatorError.accountSubmissionNotReady }
        guard explicitConsent else { throw HuaweiPairingCoordinatorError.explicitConsentRequired }

        do {
            let payload = try HuaweiAccountCommand.requestPayload(accountID: accountID, capabilities: capabilities)
            let response = try session.request(
                serviceID: HuaweiAccountCommand.serviceID,
                commandID: HuaweiAccountCommand.commandID,
                payload: payload,
                encrypted: true,
                responseProtection: .allowPlaintext,
                overallDeadline: overallDeadline,
                // After authentication the watch immediately pushes DataSync/weather/etc. requests
                // (Gadgetbridge routes them to AsynchronousResponse). Skip them while waiting.
                ignoreUnsolicited: true
            )
            let assessment = try HuaweiAccountCommand.assessResponse(response.payload)
            try state.advance(to: .accountSubmitted)
            return HuaweiAccountSubmissionReport(assessment: assessment, stage: state.stage)
        } catch {
            state.disconnectAfterFailure()
            session.close()
            throw error
        }
    }
}

# Porting map

Where every Swift file in `macos/Sources` and every Swift test peer lands in the Rust workspace,
and which Gadgetbridge Java files are its spec. Production paths are relative to `macos/Sources/`;
test paths are written in full. Gadgetbridge paths are relative to the root of a Gadgetbridge
checkout, `app/src/main/java/nodomain/freeyourgadget/gadgetbridge/`.

The rule from `AGENTS.md` still holds: Swift won only where `docs/fit4-connection-flow.md` or
`docs/data/fit4-observed.md` documents real-watch behaviour; otherwise Gadgetbridge is the spec.
With the Swift sources gone, Gadgetbridge plus the Fit 4 docs are the spec.

The Swift sources listed below were removed in commit `e8412f6` ("Retire the Swift CLI and keep
only the Bluetooth helper"). `git show e8412f6^:macos/Sources/<file>` (or
`git show e8412f6^:macos/Tests/<file>`) shows the original. The table is kept as history; the rows
marked **still in tree** are the macOS Bluetooth helper that remains.

## Production sources

| Swift file | Rust module | Lane | Gadgetbridge Java files |
|---|---|---|---|
| `HuaweiWatchCore/HuaweiProtocol.swift` | `crates/huabridge-proto/src/{crc,tlv,frame,message}.rs`, `codec/link.rs` | 0a, A | `devices/huawei/HuaweiPacket.java`, `HuaweiTLV.java`, `packets/DeviceConfig.java` |
| `HuaweiWatchCore/HuaweiTrace.swift` | `crates/huabridge-proto/src/trace.rs` | 0a | — |
| `HuaweiWatchCore/HuaweiCommandSession.swift` | `crates/huabridge-proto/src/policy.rs`, `crates/huabridge-transport/src/lib.rs`, `crates/huabridge-session/src/channel.rs` | 0a, F, Session-1 | `service/devices/huawei/HuaweiSupportProvider.java` |
| `HuaweiWatchCore/HuaweiAuthentication.swift` | `crates/huabridge-proto/src/auth/{legacy,path}.rs`, `codec/security.rs` | B2, A | `packets/DeviceConfig.java`, `requests/GetAuthRequest.java`, `requests/GetSecurityNegotiationRequest.java` |
| `HuaweiWatchCore/HuaweiAuthenticationExchanges.swift` | `crates/huabridge-proto/src/auth/legacy.rs`, `codec/security.rs` | B2, A | `requests/GetDeviceStatusRequest.java`, `GetAuthRequest.java`, `GetSecurityNegotiationRequest.java`, `GetBondRequest.java`, `GetBondParamsRequest.java`, `GetPincodeRequest.java` |
| `HuaweiWatchCore/HuaweiHiChainClassic.swift` | `crates/huabridge-proto/src/auth/hichain_classic.rs` | B2 | `service/devices/huawei/HiChainPakeUtils.java`, `requests/GetHiChainRequest.java`, `requests/GetHiChainPakeRequest.java` |
| `HuaweiWatchCore/HuaweiPairingIntent.swift` | `crates/huabridge-proto/src/auth/path.rs` | B2 | `devices/huawei/HuaweiCoordinator.java`, `HuaweiBRCoordinator.java` |
| `HuaweiWatchCore/HuaweiPairingCoordinator.swift` | `crates/huabridge-session/src/connect.rs` | Session-1 | `service/devices/huawei/HuaweiBRSupport.java`, `HuaweiSupportProvider.java` |
| `HuaweiWatchCore/HuaweiCredentials.swift` | `crates/huabridge-session/src/credentials.rs` | Session-1 | `service/devices/huawei/HiChainPakeUtils.java`, `devices/huawei/HuaweiCoordinator.java` |
| `HuaweiWatchCore/HuaweiFileCredentialStore.swift` | `crates/huabridge-store/src/credential_file.rs` | G | — (Swift-only file format) |
| `HuaweiWatchCore/HuaweiEnvelopeCipher.swift` | `crates/huabridge-proto/src/crypto/envelope.rs` | B1 | `devices/huawei/HuaweiPacket.java`, `HuaweiCrypto.java` |
| `HuaweiWatchCore/HuaweiTransactionCrypto.swift` | `crates/huabridge-proto/src/crypto/{primitives,digest,random}.rs` | B1 | `devices/huawei/HuaweiCrypto.java`, `HuaweiPacket.java` |
| `HuaweiWatchCore/HuaweiEncryptedCommandSession.swift` | `crates/huabridge-session/src/channel.rs` | Session-1 | `HuaweiSupportProvider.java`, `HuaweiPacket.java` |
| `HuaweiWatchCore/HuaweiDataChannel.swift` | `crates/huabridge-session/src/channel.rs` | Session-1 | `HuaweiSupportProvider.java` |
| `HuaweiWatchCore/HuaweiCapabilityDiscovery.swift` | `crates/huabridge-proto/src/codec/capabilities.rs` | A | `requests/GetSupportedServicesRequest.java`, `GetSupportedCommandsRequest.java`, `GetExpandCapabilityRequest.java` |
| `HuaweiWatchCore/HuaweiCapabilityTable.swift` | `crates/huabridge-proto/src/codec/capabilities.rs` | A | `devices/huawei/HuaweiCoordinator.java` |
| `HuaweiWatchCore/HuaweiAccountCommand.swift` | `crates/huabridge-proto/src/codec/account.rs` | A | `packets/AccountRelated.java`, `requests/SendExtendedAccountRequest.java`, `SendAccountRequest.java` |
| `HuaweiWatchCore/HuaweiAccountSource.swift` | `crates/huabridge-session/src/account.rs` | Session-1 | — (CLI-only account id source) |
| `HuaweiWatchData/HuaweiDataEncoding.swift` | `crates/huabridge-proto/src/codec/encoding.rs` | A | `HuaweiTLV.java` |
| `HuaweiWatchData/HuaweiDeviceReader.swift` | `crates/huabridge-proto/src/codec/device.rs` | A | `packets/DeviceConfig.java`, `requests/GetProductInformationRequest.java`, `GetBatteryLevelRequest.java`, `GetSettingRelatedRequest.java`, `GetWearStatusRequest.java`, `GetConnectStatusRequest.java` |
| `HuaweiWatchData/HuaweiActivityReader.swift` | `crates/huabridge-proto/src/codec/activity.rs` | C1 | `packets/FitnessData.java`, `requests/GetFitnessTotalsRequest.java`, `GetStepDataCountRequest.java`, `GetStepDataRequest.java` |
| `HuaweiWatchData/HuaweiWorkoutReader.swift` | `crates/huabridge-proto/src/codec/workout.rs` | C2 | `service/devices/huawei/HuaweiWorkoutSyncManager.java`, `HuaweiWorkoutGbParser.java`, `packets/Workout.java` |
| `HuaweiWatchData/HuaweiAlarmReader.swift` | `crates/huabridge-proto/src/codec/alarms.rs` | C4 | `packets/Alarms.java`, `requests/GetEventAlarmList.java`, `GetSmartAlarmList.java` |
| `HuaweiWatchData/HuaweiWatchfaceReader.swift` | `crates/huabridge-proto/src/codec/watchface.rs` | C4 | `service/devices/huawei/HuaweiWatchfaceManager.java`, `packets/Watchface.java`, `requests/GetWatchfaceParams.java`, `GetWatchfacesList.java`, `GetWatchfacesNames.java` |
| `HuaweiWatchData/HuaweiSimpleReaders.swift` | `crates/huabridge-proto/src/codec/{apps,music,contacts}.rs` | C4 | `service/devices/huawei/HuaweiAppManager.java`, `HuaweiMusicManager.java`, `packets/{App,MusicControl,Contacts}.java` |
| `HuaweiWatchData/HuaweiFileDownloader.swift` | `crates/huabridge-proto/src/codec/file_transfer.rs` | C3 | `service/devices/huawei/HuaweiFileDownloadManager.java`, `packets/FileDownloadService2C.java`, `FileDownloadService0A.java` |
| `HuaweiWatchData/HuaweiFileParsers.swift` | `crates/huabridge-proto/src/parsers/{sequence,stress,gps,pdr,ecg}.rs` | C1, C2 | `service/devices/huawei/HuaweiTrueSleepSequenceDataParser.java`, `HuaweiWorkoutGbParser.java`, `packets/ECG.java`, `packets/Stress.java` |
| `HuaweiWatchData/HuaweiFileReader.swift` | `crates/huabridge-session/src/areas/mod.rs` | Session-2 | `HuaweiFileDownloadManager.java` |
| `HuaweiWatchData/HuaweiP2PReader.swift` | `crates/huabridge-proto/src/codec/p2p.rs` | C3 | `service/devices/huawei/HuaweiP2PDataDictionarySyncService.java`, `p2p/HuaweiBaseP2PService.java`, `packets/P2P.java` |
| `HuaweiWatchData/HuaweiWatchData.swift` | `crates/huabridge-session/src/{fetch.rs,areas/mod.rs}` | Session-2 | — (Swift-only area enum and options) |
| `HuaweiWatchData/HuaweiWatchDataFetcher.swift` | `crates/huabridge-session/src/areas/mod.rs` | Session-2 | `HuaweiSupportProvider.java` (initialization order and gates) |
| `HuaweiWatchMacBT/BluetoothClient.swift` **still in tree** | `crates/huabridge-transport/src/swift_helper/{protocol,process}.rs`, `macos/Sources/HuaweiBTHelper/` | F, E | — (macOS IOBluetooth only) |
| `macos/Sources/HuaweiBTHelper/**` **still in tree** | `crates/huabridge-transport/src/swift_helper/**` | E | — (NDJSON helper, `docs/helper-protocol.md`) |
| `HuaweiFitCLI/CommandLine.swift` | `apps/cli/src/{main,commands,output}.rs` | P | — |
| `HuaweiFitCLI/main.swift` | `apps/cli/src/main.rs` | P | — |
| `HuaweiFitCLI/PairingClient.swift` | `apps/cli/src/{commands,backend}.rs` | P | `HuaweiBRSupport.java` (intent selection) |
| `HuaweiFitCLI/WatchConnection.swift` | `crates/huabridge-session/src/connect.rs` | Session-1 | `HuaweiBRSupport.java` |
| `HuaweiFitCLI/SampleStore.swift` | `apps/cli/src/samples.rs` | P | — |

## Test peers

| Swift test file | Rust module | Lane | Gadgetbridge Java files |
|---|---|---|---|
| `macos/Tests/HuaweiFitCLITests/ProtocolTests.swift` | `crates/huabridge-proto/src/{crc,tlv,frame}.rs` | 0a | `HuaweiPacket.java`, `HuaweiTLV.java` |
| `macos/Tests/HuaweiFitCLITests/TransactionCryptoTests.swift` | `crates/huabridge-proto/src/crypto/envelope.rs` | B1 | `HuaweiPacket.java`, `HuaweiCrypto.java` |
| `macos/Tests/HuaweiFitCLITests/HiChainClassicTests.swift` | `crates/huabridge-proto/src/auth/hichain_classic.rs` | B2 | `HiChainPakeUtils.java` |
| `macos/Tests/HuaweiFitCLITests/AuthenticationExchangeTests.swift` | `crates/huabridge-proto/src/auth/legacy.rs` | B2 | `GetAuthRequest.java`, `GetSecurityNegotiationRequest.java` |
| `macos/Tests/HuaweiFitCLITests/AuthenticationAndAccountTests.swift` | `crates/huabridge-proto/src/auth/legacy.rs`, `codec/account.rs` | B2, A | `SendExtendedAccountRequest.java` |
| `macos/Tests/HuaweiFitCLITests/AuthenticationCoordinatorTests.swift` | `crates/huabridge-session/src/connect.rs`, `crates/huabridge-sim/src/auth/` | Session-1, S1 | `HuaweiSupportProvider.java` |
| `macos/Tests/HuaweiFitCLITests/AccountSourceTests.swift` | `crates/huabridge-session/src/account.rs` | Session-1 | — |
| `macos/Tests/HuaweiFitCLITests/FileCredentialStoreTests.swift` | `crates/huabridge-store/src/credential_file.rs` | G | — |
| `macos/Tests/HuaweiWatchMacBTTests/BluetoothDiscoveryTests.swift` **still in tree** | `crates/huabridge-transport/src/mock.rs` (Swift side now covers only the SDP lifecycle) | F | — |
| `macos/Tests/HuaweiFitCLITests/DataReaderTests.swift` | `crates/huabridge-sim/src/areas/`, `crates/huabridge-proto/src/codec/` | S2a, S2b, C1–C4 | the per-area request/packet files above |
| `macos/Tests/HuaweiFitCLITests/SessionAndMockTests.swift` | `crates/huabridge-sim/src/{auth,engine,scenario}.rs` | S1, S3 | `HuaweiSupportProvider.java` |
| `macos/Tests/HuaweiFitCLITests/Support/MockWatch.swift` | `crates/huabridge-sim/src/auth/` | S1 | `HiChainPakeUtils.java` (peer side) |

## Rust-only modules

These have no Swift counterpart and are filled by their lanes: `huabridge-devices` (model registry,
lane D), `huabridge-store` (SQLite and export, lane G), `huabridge-sim` (simulator, S1/S2a/S2b/S3/R),
`huabridge-transport::swift_helper` (helper client, lane F), `apps/desktop` (Tauri, lanes H/W) and
`huabridge_proto::policy` (command allow-lists, Phase 0a).

# NOTICE

HuaBridge — an unofficial desktop and CLI companion for Huawei watches

Copyright (C) 2026 Vitor Kieling

This project is free software: you can redistribute it and/or modify it under the terms of the
GNU Affero General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version. It is distributed in the hope that it will
be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
FITNESS FOR A PARTICULAR PURPOSE. The full license text is in [`LICENSE`](LICENSE); the same text
is mirrored as [`LICENSES/AGPL-3.0-or-later.txt`](LICENSES/AGPL-3.0-or-later.txt).

Source code and issue tracker: <https://github.com/vkieling/huabridge>

## Derived from Gadgetbridge

The Huawei watch protocol knowledge in this project is derived from
[Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge), which is licensed under
AGPL-3.0-or-later. The authentication, HiChain, packet, TLV, command-session, request/response and
data-parser behaviour documented and implemented here was ported from Gadgetbridge's Huawei device
support to Rust and modified, 2026. The port is not a line-by-line translation: it restructures
the protocol into a sans-IO crate graph and adds its own transport, simulator and desktop layers.

### Upstream copyright notices

The following notices are reproduced from the headers of the Gadgetbridge Java files that were
consulted or ported, deduplicated across those files; each line appears exactly as it does in at
least one upstream header. Names and spellings are kept as they appear upstream (including both
`Vitalii Tomin` and `Vitaly Tomin`, and both `Damien Gaignon` and `Gaignon Damien`).

- Copyright (C) 2015-2024 Andreas Shimokawa, Carsten Pfeiffer, Daniel Dakhno, Daniele Gobbetti, José Rebelo, Taavi Eomäe
- Copyright (C) 2015-2026 Andreas Shimokawa, Arjan Schrijver, Carsten Pfeiffer, Daniel Dakhno, Daniele Gobbetti, José Rebelo, Petr Vaněk, Taavi Eomäe, Uwe Hermann, Thomas Kuehne
- Copyright (C) 2021-2024 Andreas Shimokawa, Damien Gaignon, José Rebelo
- Copyright (C) 2022-2024 Damien Gaignon, José Rebelo
- Copyright (C) 2024 Damien Gaignon
- Copyright (C) 2024 Damien Gaignon, Guido Jäkel, Martin.JM
- Copyright (C) 2024 Damien Gaignon, José Rebelo
- Copyright (C) 2024 Damien Gaignon, José Rebelo, Martin.JM
- Copyright (C) 2024 Damien Gaignon, Martin.JM
- Copyright (C) 2024 Damien Gaignon, Martin.JM, Vitalii Tomin
- Copyright (C) 2024 Damien Gaignon, Vitalii Tomin
- Copyright (C) 2024 Martin.JM
- Copyright (C) 2024 Martin.JM, Me7c7
- Copyright (C) 2024 Me7c7
- Copyright (C) 2024 Me7c7, Vitalii Tomin
- Copyright (C) 2024 Vitalii Tomin
- Copyright (C) 2024 Vitaly Tomin
- Copyright (C) 2024 Vitaly Tomin, Gaignon Damien
- Copyright (C) 2024-2025 Me7c7, José Rebelo
- Copyright (C) 2024-2026 Damien Gaignon, Martin.JM
- Copyright (C) 2025 José Rebelo
- Copyright (C) 2025 Me7c7
- Copyright (C) 2025 Vitalii Tomin
- Copyright (C) 2026 José Rebelo
- Copyright (C) 2026 Martin.JM
- Copyright (C) 2026 Vitalii Tomin
- Copyright (C) 2026 Vitaliy Tomin
- Copyright (C) 2026 liberodark

A few upstream files that inform the data readers (`HuaweiEcgDataProvider.java`,
`HuaweiEcgFileParser.java`, `HuaweiPdrParser.java`, `HuaweiSequenceDataParserBase.java` and
`activities/charts/HeartRatePeriodFragment.java`) carry no copyright header of their own in the
checked-out revision; they are covered by Gadgetbridge's project license.

### Upstream files consulted or ported

Including but not limited to:

- Main device support (`app/src/main/java/nodomain/freeyourgadget/gadgetbridge/devices/huawei/`):
  `HuaweiPacket.java`, `HuaweiTLV.java`, `HuaweiCrypto.java`, `HuaweiConstants.java`,
  `HuaweiCoordinator.java`, `HuaweiState.java`, `HuaweiUtil.java`, `HuaweiSampleProvider.java`,
  `HuaweiMusicUtils.java`, `HuaweiSequenceDataFileParser.java`,
  `HuaweiSequenceDataParserBase.java`, `HuaweiTrueSleepSequenceDataParser.java`,
  `HuaweiStressParser.java`, `HuaweiEcgFileParser.java`, `HuaweiEcgDataProvider.java`,
  `HuaweiGpsParser.java`, `HuaweiPdrParser.java`, `HuaweiInstallHandler.java`,
  `HuaweiBRCoordinator.java`, `HuaweiLECoordinator.java`, and the per-model coordinator files
  under `devices/huawei/*/` (HuaweiWatchFit*, HuaweiWatchGT*, HuaweiBand* and HonorWatch* /
  HonorBand* coordinators).
- Packet definitions (`devices/huawei/packets/`): `AccountRelated.java`, `Alarms.java`,
  `App.java`, `Contacts.java`, `DataSync.java`, `DeviceConfig.java`, `ECG.java`,
  `EphemerisFileUpload.java`, `FileDownloadService0A.java`, `FileDownloadService2C.java`,
  `FileUpload.java`, `FitnessData.java`, `MusicControl.java`, `Notifications.java`, `OTA.java`,
  `P2P.java`, `Stress.java`, `Watchface.java`, `Workout.java`.
- Services (`service/devices/huawei/`): `AsynchronousResponse.java`, `HiChainPakeUtils.java`,
  `HonorBRSupport.java`, `HuaweiAppManager.java`, `HuaweiBRSupport.java`,
  `HuaweiDataSyncFeatureManager.java`, `HuaweiDataSyncManager.java`,
  `HuaweiFileDownloadManager.java`, `HuaweiFwHelper.java`, `HuaweiMusicManager.java`,
  `HuaweiSupportProvider.java`, `HuaweiUploadManager.java`, `HuaweiWatchfaceManager.java`,
  `HuaweiWorkoutGbParser.java`, `HuaweiWorkoutSyncManager.java`,
  `p2p/HuaweiBaseP2PService.java`, `p2p/HuaweiP2PDataDictionarySyncService.java`.
- Requests (`service/devices/huawei/requests/`): `GetAuthRequest.java`,
  `GetBatteryLevelRequest.java`, `GetBondParamsRequest.java`, `GetBondRequest.java`,
  `GetConnectStatusRequest.java`, `GetDeviceStatusRequest.java`, `GetEventAlarmList.java`,
  `GetExpandCapabilityRequest.java`, `GetFitnessTotalsRequest.java`, `GetHiChainPakeRequest.java`,
  `GetHiChainRequest.java`, `GetLinkParamsRequest.java`, `GetPhoneInfoRequest.java`,
  `GetPincodeRequest.java`, `GetProductInformationRequest.java`,
  `GetSecurityNegotiationRequest.java`, `GetSettingRelatedRequest.java`,
  `GetSmartAlarmList.java`, `GetStepDataCountRequest.java`, `GetStepDataRequest.java`,
  `GetSupportedCommandsRequest.java`, `GetSupportedServicesRequest.java`,
  `GetWatchfaceParams.java`, `GetWatchfacesList.java`, `GetWatchfacesNames.java`,
  `GetWearStatusRequest.java`, `SendAccountRequest.java`, `SendExtendedAccountRequest.java`,
  `SendFileUploadAck.java`, `SendFileUploadChunk.java`, `SendFileUploadComplete.java`,
  `SendFileUploadHash.java`, `SendFileUploadInfo.java`, `SendMusicOperation.java`,
  `SendSetUpDeviceStatusRequest.java`, `SendUploadMusicFileInfoResponse.java`,
  `SendWatchfaceConfirm.java`, `SendWatchfaceOperation.java`.
- Supporting files elsewhere in the Gadgetbridge tree: `util/CryptoUtils.java`,
  `impl/GBDevice.java`, `impl/GBDeviceCandidate.java`, `deviceevents/GBDeviceMusicUpdate.java`,
  `service/btbr/BtBRQueue.java`, `activities/musicmanager/MusicManagerActivity.java`,
  `activities/charts/HeartRatePeriodFragment.java`.

## Third-party components

The Rust and JavaScript dependencies, the bundled IBM Plex fonts, the vendored icon paths and
their licenses are listed in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). The full license
texts are collected in [`LICENSES/`](LICENSES/). `THIRD_PARTY_NOTICES.md` is generated from
`Cargo.lock` and `apps/desktop/ui/package-lock.json` by
`scripts/third-party-notices.sh`.

## No affiliation

HuaBridge is an unofficial project. It is not affiliated with, endorsed by, sponsored by or
supported by Huawei, Honor, Google/YouTube, Spotify, Apple, Pocket Casts, Freeyourgadget or the
Gadgetbridge project. Product names, logos and trademarks — including Huawei, Honor, Watch Fit,
Google, YouTube, YouTube Music, Spotify, Apple, Apple Music and Pocket Casts — are the property of
their respective owners and are used only to identify the devices and services involved.

## Device state and no warranty

This software talks to a real watch over Bluetooth and can send commands that change the device's
state (pairing/trust records, music files, watch faces and similar). Behaviour differs between
models, firmware versions and phone pairings, and an interrupted or unexpected exchange can leave
the watch, its pairing with your phone, or Huawei Health in a state this project cannot repair.

Back up what matters, keep Huawei Health working, and use the software at your own risk. It is
provided "as is", without warranty of any kind, express or implied, and the authors are not liable
for damage to devices, data loss, voided warranties or any other consequence of use. This notice
is not legal advice.

This proof of concept was developed with reference to the Huawei protocol implementation in Gadgetbridge:
https://github.com/Freeyourgadget/Gadgetbridge

Relevant upstream source areas include `devices/huawei/HuaweiPacket.java`, `HuaweiTLV.java`, `HuaweiCrypto.java`, `packets/DeviceConfig.java`, and the request implementations `GetLinkParamsRequest.java`, `GetAuthRequest.java`, `GetSecurityNegotiationRequest.java`, and `SendExtendedAccountRequest.java`.

The authentication, HiChain and account-command code in this PoC was implemented from the behavior and wire layouts in those files (plus `GetHiChainRequest.java` and `GetPincodeRequest.java`) and validated against a Huawei Watch Fit 4.

The read-only data readers and file parsers follow `HuaweiSupportProvider.java`, `HuaweiWorkoutSyncManager.java`, `HuaweiWorkoutGbParser.java`, `HuaweiFileDownloadManager.java`, `HuaweiP2PDataDictionarySyncService.java`, `HuaweiSequenceDataFileParser.java`, `HuaweiTrueSleepSequenceDataParser.java`, `HuaweiStressParser.java`, `HuaweiEcgFileParser.java`, `HuaweiGpsParser.java` and `HuaweiPdrParser.java`.

Copyright (C) Gadgetbridge contributors. The PoC is licensed under AGPL-3.0-or-later; see `LICENSE`.

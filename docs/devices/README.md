# Device registry

`crates/huabridge-devices/src/registry.rs` is a table of every Huawei and Honor watch and band
this build knows about, so the app can recognise a device by its Bluetooth name and know its
transport and likely authentication mode. The code keeps this table and
`crates/huabridge-devices/tests/registry.rs` keeps it honest (one test fails if this page and the
table disagree).

Sources: the documented behaviour of each model, the Watch Fit 4 traces
([`docs/fit4-connection-flow.md`](../fit4-connection-flow.md),
[`docs/data/fit4-observed.md`](../data/fit4-observed.md)) and the live Honor MagicWatch 2
observations ([`honor-magicwatch-2.md`](honor-magicwatch-2.md)). Where the documented behaviour and
a real trace disagree, the trace wins for that model; the documentation is the spec for every other
row.

## Support tiers and the HarmonyOS Watch Fit family

Every row has one of three [`Support`](../../crates/huabridge-devices/src/profile.rs) tiers:

| Tier | Meaning | Watch writes |
|---|---|---|
| `verified` | Real hardware confirmed the profile end to end (`verification.md` §8): the Huawei Watch Fit 4 and the Honor MagicWatch 2. | allowed |
| `experimental` | The row borrows a verified model's behaviour and has no trace of its own, pending hardware verification: the Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro borrow the Fit 4's, the Huawei Watch GT 2 (Pro) the Honor MagicWatch 2's. | allowed only after a one-time-per-operation warning confirmation |
| `unverified` | No source states the model's protocol behaviour. | blocked |

`ModelFamily::HarmonyFit` groups the HarmonyOS Watch Fit line: **Fit 3, Fit 4, Fit 4 Pro, Fit 5
and Fit 5 Pro**. The five models differ only in presentation: the experimental marker, the name
pattern and name resource, emoji support and the device kind. None changes the transaction
envelope (it stays on), the authentication path or a capability. There are no model-specific
branches for these watches elsewhere: the transport comes from the family, the auth path from
LinkParams and the features from the capability exchange.

The **Huawei Watch GT 2 (Pro)** is `experimental`, inheriting `Quirks::HONOR_MAGICWATCH_2`.
`HuaweiWatchGT2Coordinator` and `HonorMagicWatch2Coordinator` both extend `HuaweiBRCoordinator`
(Bluetooth Classic, Huawei SDP UUID) on the same Kirin A1 platform and override nothing that
changes the protocol, with one exception: the MagicWatch 2 overrides `isTransactionCrypted()` to
`false`, the GT 2 keeps the base `true`. The GT 2 row therefore keeps the transaction envelope.
Legacy authentication with the envelope on has not run on any watch; the first GT 2
`diagnose --report` and `pair` are the evidence that promotes or corrects the row. The GT 2e is a
different, Bluetooth LE model and stays untested.

The four non-Fit-4 rows are `experimental`, pending a hardware run of their own. They record:

- `quirks: Quirks::WATCH_FIT_4` with `quirks_source:
  QuirksSource::InheritedFrom("watch-fit-4")` — the behaviour is borrowed, not observed;
- `transactions_encrypted: true` (the family default);
- `auth_hint: Unknown` (the path is negotiated per connection);
- `upload_rate_hint: None` and `connection_time_limit: None` — the Fit 4's measured 71 KiB/s and
  its resolved connection budget are never copied;
- `watchface_screen: 408×480` (`HWHD13`), from published specifications:
  [Fit 3](https://consumer.huawei.com/uk/wearables/watch-fit3/specs/) 1.82" AMOLED 408×480,
  [Fit 4 Pro](https://consumer.huawei.com/en/wearables/watch-fit4-pro/specs/) 1.82" AMOLED
  480×408, [Fit 5](https://consumer.huawei.com/ae-en/wearables/watch-fit5/specs/) 1.82" AMOLED
  480×408, and [Fit 5 Pro](https://consumer.huawei.com/en/wearables/watch-fit5-pro/specs/) 1.92"
  LTPO AMOLED 480×408 (the launch coverage lists the same 480×408 pixel count). The live value
  still comes from `27/01`; a published-spec mismatch is a finding for `verification.md`, not a
  reason to override the watch's answer.

No source documents a protocol deviation for these models, so inheriting the Fit 4 profile is
the evidence-based default; a real-watch run (`verification.md`) is the way to promote a row to
`verified` and replace the inherited quirks with observations of its own.

The **Honor MagicWatch 2** is the other verified row with its own evidence: Classic over the Huawei
SDP UUID, the legacy `01/13` digest (its `01/01` reply has no support type), no `1a/05`/`1a/06`
account service, plaintext transactions, one `01/05` set-time during `pair`, and a 1.5 s pause
between live area connections. [`honor-magicwatch-2.md`](honor-magicwatch-2.md) records the
observations; `Quirks::HONOR_MAGICWATCH_2` is the model's own set, not the Fit 4's.

## How a name is matched

A model advertises its Bluetooth name as its prefix plus a serial, so the matcher is
case-insensitive and the prefix must appear in the whole name. The registry stores only the
prefix, trailing dash included (`huawei watch fit 4-`), and matches it as a case-insensitive
substring: a watch advertising `HUAWEI WATCH FIT 3` without a serial suffix is **not** recognised.

Some prefixes contain others (`huawei watch fit-` vs `huawei watch fit 2-`, `honor watch 5-` vs
`honor watch 5 pro-`). `Registry::lookup` returns the entry with the **longest** matching pattern,
which selects the more specific model.

`HUAWEI FreeBuds …`, `HUAWEI FreeClip …` and `HUAWEI FreeArc` are headphones and are deliberately
absent, so they stay unknown.

## Transport and the SDP service

The model family, not the individual model, decides both:

| Family | Transport | SDP service UUID |
|---|---|---|
| Huawei Classic | Bluetooth Classic | `82FF3820-8411-400C-B85A-55BDB32CF060` |
| Honor Classic | Bluetooth Classic | `C9770A18-4C3D-453A-8AAF-D7EC7BBD2785` |
| Huawei LE | Bluetooth Low Energy | — (no RFCOMM) |

The MagicWatch 2, Watch GS 3 and Watch GS Pro use the **Huawei** UUID despite the Honor name; only
the Honor Watch 4, Watch 5, Watch 5 Pro and Watch 6 use the Honor UUID. The first-generation Honor
MagicWatch is an LE model, not a Classic one.

The RFCOMM channel is not part of the registry: it comes from the SDP record at connect time (16
on the development Watch Fit 4, see the connection-flow document). macOS asks IOBluetooth for the
cached record; Linux asks BlueZ to resolve it through a registered RFCOMM client profile, because
the BlueZ D-Bus API does not expose the channel (see [`../linux.md`](../linux.md)).

## Authentication hints

`auth_hint` is set only where a source states the mode:

- **Watch Fit 4** — `HiChainClassic`. `01/33` SecurityNegotiation returns auth type `0x02` once
  bound and `0x01` before, and both select HiChain 3 through the XOR rule.
- **Honor MagicWatch 2** — `Legacy`. The `01/01` reply omits tag `07`, the client defaults the
  absent support type to `0x00`, and the `01/13` digest is the one that answered
  ([`honor-magicwatch-2.md`](honor-magicwatch-2.md)).
- **Honor Watch 5, Watch 5 Pro, Watch 6** — these three models always run the Honor PAKE/STS
  stack. The contract `AuthHint` has no PAKE variant, so the table reports `Unknown` rather than
  wrongly claiming classic HiChain. Adding a variant would be a deliberate change to the shared
  contract.
- **Every other model** — `Unknown`, which is accurate: the mode is negotiated per connection
  from LinkParams' device support type (4 → HiChain 3, 2/8 → HiChain Lite, 0/1/3 → HiChain).

## Transaction encryption and the other profile fields

`transactions_encrypted` defaults to `true`; eight registry rows set it to `false`
(`HonorMagicWatch2`, `HonorWatch4`, `HonorWatch5`, `HonorWatch5Pro`, `HonorWatch6`,
`HonorWatchGS3`, `HonorWatchGSPro`, `HuaweiTalkBandB6`). Two more models (talk band B7, band A2)
have no registry row yet, and headphones are deliberately absent. A plaintext model still authenticates and keeps the session
key; only the post-auth envelope is skipped (`docs/architecture.md`, "Behaviour carried by the
profile").

`upload_rate_hint` and `connection_time_limit` are `None` for every row except the verified Fit 4's
measured rate; `watchface_screen` is an optional expectation only and the live value comes from
`27/01`.

The Honor MagicWatch 2 is the second row the simulator can play (`docs/sim.md`, "Models"). It is
the offline test for a plaintext coordinator: Classic transport, the observed `01/01` reply without
a support type (the client defaults it to `0x00` and takes the legacy `01/13` digest), no `1a/05`
or `1a/06` account command, `transactions_encrypted: false`, `Quirks::HONOR_MAGICWATCH_2` and
`Support::Verified`. Its capability map drops music and watchface management, so those areas are
skipped from the watch's own answer. `pair` sends the one approved `01/05` set-time on this legacy
path; a read never does.

## Quirks and verification

Two rows are `verified`, both on real hardware. The **Watch Fit 4** carries eleven observed quirks
from the two Fit 4 documents and `docs/data/music-upload.md`. The four experimental non-Fit-4 Fit
rows carry the same
`Quirks::WATCH_FIT_4` set but mark `quirks_source` as `inherited from watch-fit-4`. The **Honor
MagicWatch 2** carries `Quirks::HONOR_MAGICWATCH_2` with `QuirksSource::Observed`; its
[observations page](honor-magicwatch-2.md) names the four flags, and only the 1.5 s area pause is
read by a consumer (the desktop live sync). The experimental Watch GT 2 (Pro) borrows that set.
Every other row is `unverified` with `Quirks::NONE`; a
quirk stays off until a trace of that model shows it. Some models have per-model capability
overrides, but capability gating in this workspace comes from the watch itself (`01/02`, `01/03`,
`01/37`), so the registry does not repeat them.

Watch writes (music upload/delete and watchface activation/deletion) follow the tier in the
backend and in the CLI:

- `verified` writes normally;
- `experimental` needs a one-time-per-operation acknowledgement. The desktop shows the warning
  "Experimental support: <model> hasn't been tested with this app; it uses a verified model's
  protocol behaviour. Continue?" in the confirmation dialog; the CLI requires `--experimental-ok` and otherwise prints
  the same sentence with the re-run instruction. The backend enforces the flag, so a UI that
  skips the dialog still cannot write;
- `unverified` is refused: "This model isn't verified yet; changes to the watch are disabled."

Pairing, connecting and read-only reads remain available for every tier.

[`verification.md`](verification.md) is the runbook for promoting one row: authorization and
watch prompts, the one-attempt rule, `diagnose --report`, the trace rules, the per-area read pass,
where a deviation becomes a `Quirks` flag, and the evidence template for flipping `verified`.

## Unknown devices

`Registry::resolve` answers `DeviceMatch::Unknown(UnknownDevice { name, transport: None })` for an
unrecognised name: no transport claim, no quirks, no capabilities. The caller discovers the
transport from the advertised services and every capability from the watch, and treats the device
as read-only until that discovery has answered — the same rule the Fit 4 documents apply before
LinkParams and the capability exchange.

The registry's `UnknownDevice` is not a promise about every front end. The CLI live path refuses
an unmatched advertised name. The desktop live path (`AppState::profile_for`) cannot refuse the
watch the user picked, so it returns `DeviceProfile::unverified(name)` instead: `Quirks::NONE`,
`Support::Unverified`, `AuthHint::Unknown` and no name patterns. That profile allows pairing,
connecting and read-only reads (the watch's own capability answer still decides what is read) but
every watch write is refused. `watch_fit_4()` is only returned when the advertised name, the stored
model, an exact display label/id or the `SYA-B19` alias positively identifies the Fit 4; see
`docs/architecture.md`, "Selection at the front ends".

## Models

Status is `verified` for the Watch Fit 4 and the Honor MagicWatch 2, `experimental` for an
inherited row that has not been promoted (the Fit 3, Fit 4 Pro, Fit 5, Fit 5 Pro and GT 2 (Pro)), and `untested` for everything
else. The Fit 4 keeps the contract profile id `watch-fit-4` (from
`DeviceProfile::watch_fit_4()`); every other id is the kebab-case model name.

<!-- registry:begin -->
| Model | id | Transport | SDP | Source file | Status |
|---|---|---|---|---|---|
| Huawei Watch Fit 4 | `watch-fit-4` | Classic | Huawei | `devices/huawei/huaweiwatchfit4pro/HuaweiWatchFit4ProCoordinator.java` | verified |
| Huawei Watch 3 (Pro) | `huawei-watch-3` | Classic | Huawei | `devices/huawei/huaweiwatch3/HuaweiWatch3Coordinator.java` | untested |
| Huawei Watch 4 (Pro) | `huawei-watch-4` | Classic | Huawei | `devices/huawei/huaweiwatch4pro/HuaweiWatch4ProCoordinator.java` | untested |
| Huawei Watch 5 | `huawei-watch-5` | Classic | Huawei | `devices/huawei/huaweiwatch5/HuaweiWatch5Coordinator.java` | untested |
| Huawei Watch 6 | `huawei-watch-6` | Classic | Huawei | `devices/huawei/huaweiwatch6/HuaweiWatch6Coordinator.java` | untested |
| Huawei Watch 6 Pro | `huawei-watch-6-pro` | Classic | Huawei | `devices/huawei/huaweiwatch6/HuaweiWatch6ProCoordinator.java` | untested |
| Huawei Watch D2 | `huawei-watch-d2` | Classic | Huawei | `devices/huawei/huaweiwatchd2/HuaweiWatchD2Coordinator.java` | untested |
| Huawei Watch Fit 2 | `huawei-watch-fit-2` | Classic | Huawei | `devices/huawei/huaweiwatchfit2/HuaweiWatchFit2Coordinator.java` | untested |
| Huawei Watch Fit 4 Pro | `huawei-watch-fit-4-pro` | Classic | Huawei | `devices/huawei/huaweiwatchfit4pro/HuaweiWatchFit4ProCoordinator.java` | experimental |
| Huawei Watch Fit 3 | `huawei-watch-fit-3` | Classic | Huawei | `devices/huawei/huaweiwatchfit3/HuaweiWatchFit3Coordinator.java` | experimental |
| Huawei Watch Fit 5 | `huawei-watch-fit-5` | Classic | Huawei | `devices/huawei/huaweiwatchfit5/HuaweiWatchFit5Coordinator.java` | experimental |
| Huawei Watch Fit 5 Pro | `huawei-watch-fit-5-pro` | Classic | Huawei | `devices/huawei/huaweiwatchfit5pro/HuaweiWatchFit5ProCoordinator.java` | experimental |
| Huawei Watch GT 2 (Pro) | `huawei-watch-gt-2` | Classic | Huawei | `devices/huawei/huaweiwatchgt2/HuaweiWatchGT2Coordinator.java` | experimental |
| Huawei Watch GT 3 (Pro) | `huawei-watch-gt-3` | Classic | Huawei | `devices/huawei/huaweiwatchgt3/HuaweiWatchGT3Coordinator.java` | untested |
| Huawei Watch GT 4 | `huawei-watch-gt-4` | Classic | Huawei | `devices/huawei/huaweiwatchgt4/HuaweiWatchGT4Coordinator.java` | untested |
| Huawei Watch GT 5 (Pro) | `huawei-watch-gt-5` | Classic | Huawei | `devices/huawei/huaweiwatchgt5/HuaweiWatchGT5Coordinator.java` | untested |
| Huawei Watch GT 6 (Pro) | `huawei-watch-gt-6` | Classic | Huawei | `devices/huawei/huaweiwatchgt6/HuaweiWatchGT6Coordinator.java` | untested |
| Huawei Watch GT 7 | `huawei-watch-gt-7` | Classic | Huawei | `devices/huawei/huaweiwatchgt7/HuaweiWatchGT7Coordinator.java` | untested |
| Huawei Watch GT 7 Pro | `huawei-watch-gt-7-pro` | Classic | Huawei | `devices/huawei/huaweiwatchgt7/HuaweiWatchGT7ProCoordinator.java` | untested |
| Huawei Watch GT Cyber | `huawei-watch-gt-cyber` | Classic | Huawei | `devices/huawei/huaweiwatchgtcyber/HuaweiWatchGTCyberCoordinator.java` | untested |
| Huawei Watch GT Runner | `huawei-watch-gt-runner` | Classic | Huawei | `devices/huawei/huaweiwatchgtrunner/HuaweiWatchGTRunnerCoordinator.java` | untested |
| Huawei Watch GT Runner 2 | `huawei-watch-gt-runner-2` | Classic | Huawei | `devices/huawei/huaweiwatchgtrunner2/HuaweiWatchGTRunner2Coordinator.java` | untested |
| Huawei Watch Ultimate | `huawei-watch-ultimate` | Classic | Huawei | `devices/huawei/huaweiwatchultimate/HuaweiWatchUltimateCoordinator.java` | untested |
| Huawei Watch Ultimate 2 | `huawei-watch-ultimate-2` | Classic | Huawei | `devices/huawei/huaweiwatchultimate2/HuaweiWatchUltimate2Coordinator.java` | untested |
| Huawei Talk Band B6 | `huawei-talk-band-b6` | Classic | Huawei | `devices/huawei/huaweitalkbandb6/HuaweiTalkBandB6Coordinator.java` | untested |
| Huawei Watch Fit | `huawei-watch-fit` | LE | — | `devices/huawei/huaweiwatchfit/HuaweiWatchFitCoordinator.java` | untested |
| Huawei Watch GT | `huawei-watch-gt` | LE | — | `devices/huawei/huaweiwatchgt/HuaweiWatchGTCoordinator.java` | untested |
| Huawei Watch GT 2e | `huawei-watch-gt-2e` | LE | — | `devices/huawei/huaweiwatchgt2e/HuaweiWatchGT2eCoordinator.java` | untested |
| Huawei Band 2 (Pro) | `huawei-band-2` | LE | — | `devices/huawei/huaweiband2pro/HuaweiBand2ProCoordinator.java` | untested |
| Huawei Band 3 (Pro) | `huawei-band-3` | LE | — | `devices/huawei/huaweiband3pro/HuaweiBand3ProCoordinator.java` | untested |
| Huawei Band 4 (Pro) | `huawei-band-4` | LE | — | `devices/huawei/huaweiband4pro/HuaweiBand4ProCoordinator.java` | untested |
| Huawei Band (AW70) | `huawei-band-aw70` | LE | — | `devices/huawei/huaweibandaw70/HuaweiBandAw70Coordinator.java` | untested |
| Huawei Band 6 | `huawei-band-6` | LE | — | `devices/huawei/huaweiband6/HuaweiBand6Coordinator.java` | untested |
| Huawei Band 7 | `huawei-band-7` | LE | — | `devices/huawei/huaweiband7/HuaweiBand7Coordinator.java` | untested |
| Huawei Band 8 | `huawei-band-8` | LE | — | `devices/huawei/huaweiband8/HuaweiBand8Coordinator.java` | untested |
| Huawei Band 9 | `huawei-band-9` | LE | — | `devices/huawei/huaweiband9/HuaweiBand9Coordinator.java` | untested |
| Huawei Band 10 | `huawei-band-10` | LE | — | `devices/huawei/huaweiband10/HuaweiBand10Coordinator.java` | untested |
| Huawei Band 11 | `huawei-band-11` | LE | — | `devices/huawei/huaweiband11/HuaweiBand11Coordinator.java` | untested |
| Huawei Band 11 Pro | `huawei-band-11-pro` | LE | — | `devices/huawei/huaweiband11pro/HuaweiBand11ProCoordinator.java` | untested |
| Honor Magic Watch | `honor-magic-watch` | LE | — | `devices/huawei/honormagicwatch/HonorMagicWatchCoordinator.java` | untested |
| Honor MagicWatch 2 | `honor-magic-watch-2` | Classic | Huawei | `devices/huawei/honormagicwatch2/HonorMagicWatch2Coordinator.java` | verified |
| Honor Watch 4 (Pro) | `honor-watch-4` | Classic | Honor | `devices/huawei/honorwatch4/HonorWatch4Coordinator.java` | untested |
| Honor Watch 5 | `honor-watch-5` | Classic | Honor | `devices/huawei/honorwatch5/HonorWatch5Coordinator.java` | untested |
| Honor Watch 5 Pro | `honor-watch-5-pro` | Classic | Honor | `devices/huawei/honorwatch5pro/HonorWatch5ProCoordinator.java` | untested |
| Honor Watch 6 | `honor-watch-6` | Classic | Honor | `devices/huawei/honorwatch6/HonorWatch6Coordinator.java` | untested |
| Honor Watch GS 3 | `honor-watch-gs-3` | Classic | Huawei | `devices/huawei/honorwatchgs3/HonorWatchGS3Coordinator.java` | untested |
| Honor Watch GS Pro | `honor-watch-gs-pro` | Classic | Huawei | `devices/huawei/honorwatchgspro/HonorWatchGSProCoordinator.java` | untested |
| Honor Band 3 | `honor-band-3` | LE | — | `devices/huawei/honorband3/HonorBand3Coordinator.java` | untested |
| Honor Band 4 | `honor-band-4` | LE | — | `devices/huawei/honorband4/HonorBand4Coordinator.java` | untested |
| Honor Band 5 | `honor-band-5` | LE | — | `devices/huawei/honorband5/HonorBand5Coordinator.java` | untested |
| Honor Band 6 | `honor-band-6` | LE | — | `devices/huawei/honorband6/HonorBand6Coordinator.java` | untested |
| Honor Band 7 | `honor-band-7` | LE | — | `devices/huawei/honorband7/HonorBand7Coordinator.java` | untested |
| Honor Band 9 | `honor-band-9` | LE | — | `devices/huawei/honorband9/HonorBand9Coordinator.java` | untested |
| Honor Band 10 | `honor-band-10` | LE | — | `devices/huawei/honorband10/HonorBand10Coordinator.java` | untested |
<!-- registry:end -->

Not supported by this table on purpose: `Huawei FreeBuds 5i`, `Huawei FreeBuds Pro`,
`Huawei FreeBuds 6`, `Huawei FreeClip 2` and `Huawei FreeArc`, which are headphones
(`HuaweiFreebudsCoordinator` and its subclasses).

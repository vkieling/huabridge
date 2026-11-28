# Project history

Records of how the project was built, kept because they explain why the code is shaped the way
it is. Nothing in this directory describes current behaviour; [`../architecture.md`](../architecture.md)
and the top-level [`README.md`](../../README.md) do that.

## The Rust port and the lanes

The Huawei protocol was first implemented as a Swift command-line tool in `macos/`. During 2025
and 2026 it was ported to the Rust workspace in phases and parallel workstreams called **lanes**:
a small group of files per lane, with a coordinator owning the shared contracts and the merge
order. The phases created the workspace skeleton and the synthetic fixtures; the lanes then
filled in the codecs, crypto, authentication, readers, transport, store, simulator, CLI and
desktop shell. [`lane-ownership.md`](lane-ownership.md) is the original ownership table.
[`porting-map.md`](porting-map.md) maps every Swift file to its Rust module and the Gadgetbridge
Java files that specify it. [`data-reader-plan.md`](data-reader-plan.md) is the executed plan that
turned the pairing tool into a data reader. [`investigation-2026-11.md`](investigation-2026-11.md)
is the chronological record of the November 2026 SDP and pairing investigation.

The Swift CLI was removed in commit `e8412f6` ("Retire the Swift CLI and keep only the Bluetooth
helper") once the Rust implementation reached parity on a real watch. Its sources stay recoverable
from git history with `git show e8412f6^:macos/...`. Only the Bluetooth Classic helper
(`macos/HuaweiWatchMacBT` and the `HuaweiBTHelper` process) remains in the tree.

Lane and phase names occasionally survive in test module names and comments; treat them as
historical labels, not as current ownership.

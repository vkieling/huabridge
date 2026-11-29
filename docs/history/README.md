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
desktop shell. The data-reader phase turned the pairing tool into a reader for every area
Gadgetbridge reads. [`investigation-2026-11.md`](investigation-2026-11.md) is the chronological
record of the November 2026 SDP and pairing investigation.

The original lane ownership table and the Swift-to-Rust porting map were removed with the Swift CLI.
Lane and phase names occasionally survive in test module names and comments; treat them as
historical labels, not as current ownership.

The Swift CLI was removed in commit `e8412f6` ("Retire the Swift CLI and keep only the Bluetooth
helper") once the Rust implementation reached parity on a real watch. Its sources stay recoverable
from git history with `git show e8412f6^:macos/...`. Only the Bluetooth Classic helper
(`macos/HuaBridgeMacBT` and the `HuaBridgeBTHelper` process) remains in the tree.

# Third-party notices

HuaBridge is licensed under AGPL-3.0-or-later; see [`LICENSE`](LICENSE) and
[`NOTICE.md`](NOTICE.md). The components below keep their own licenses.

This file is generated from `Cargo.lock` and `apps/desktop/ui/package-lock.json`. Do not edit it
by hand. Regenerate it with:

```sh
scripts/third-party-notices.sh
```

If the worktree has no installed `node_modules`, point the generator at an installed tree:

```sh
scripts/third-party-notices.sh /path/to/HuaBridge/apps/desktop/ui/node_modules
```

The generator runs `cargo metadata --format-version 1 --locked` and reads the local npm lockfile,
the installed `node_modules` tree and the local Cargo registry sources. It does not use the
network. It lists every package in the locked Rust dependency graph (all target platforms,
including test and build dependencies) and every production package in the desktop UI lockfile.
Development-only Node packages are not shipped and are not enumerated.

For the shipped npm packages, the copyright lines and the full license text are reproduced below
from the installed packages (or their README/package metadata, when no license file is shipped);
the verbatim files are also copied to `LICENSES/npm/`. For Rust
crates, the table records the copyright line from each crate's own license files where one is
present, and the license terms are the family texts in `LICENSES/`. No dependency source code is
vendored in this repository, so each package's own copyright notices stay with its source
distribution.

## Bundled or vendored assets

| Component | Version | License | Notes |
|---|---|---|---|
| IBM Plex Sans / IBM Plex Mono | 5.3.0 | OFL-1.1 | Shipped by the desktop UI through `@fontsource/ibm-plex-sans` and `@fontsource/ibm-plex-mono`; the actual IBM copyright and OFL text are below and under `LICENSES/npm/`. |
| MapLibre GL JS | 6.19.0 | BSD-3-Clause | Route-map renderer; its actual BSD license and bundled third-party notices are below and under `LICENSES/npm/`. |
| uPlot | 1.6.32 | MIT | Chart renderer; its actual MIT text is below and under `LICENSES/npm/`. |
| React, React DOM, React Router, TanStack Query, Radix Dialog, Tauri API, TSLib | see npm sections | MIT (Tauri API: Apache-2.0 OR MIT; TSLib: 0BSD) | Front-end runtime; actual notices are below. |
| Tabler Icons path data | 3.52.0 | MIT | Vendored `<path>` geometry only, in `WorkoutKindIcon.tsx`, `MusicTabIcon.tsx` and the folder glyph of `site/assets/providers/files.svg`; the actual MIT text is in `apps/desktop/ui/src/components/TABLER_ICONS_LICENSE.md`. |
| Simple Icons path data (Spotify, YouTube, Apple Music, Pocket Casts) | 16.40.0 | CC0-1.0 | Vendored `<path>` geometry only, in `MusicTabIcon.tsx` (Pocket Casts, Apple Music) and as the white glyphs of the app-tile marks under `branding/providers/` and `site/assets/providers/` (tile wrappers are local); the CC0 text and the Simple Icons statement are in `apps/desktop/ui/src/components/TABLER_ICONS_LICENSE.md`. |

## Rust dependencies

The license column is the SPDX expression declared by the crate. The last column is the copyright
line from the crate's own license files where they provide one; otherwise it names the
`Cargo.toml` authors. The full terms for each license family are in `LICENSES/`.

| Crate | Version | License | Copyright notice |
|---|---|---|---|
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | Copyright (C) Jonas Schievink <jonasschievink@gmail.com> |
| `aead` | 0.6.1 | MIT OR Apache-2.0 | Copyright (c) 2019-2026 The RustCrypto Project Developers<br>Copyright (c) 2019 MobileCoin, LLC |
| `aes` | 0.9.4 | MIT OR Apache-2.0 | Copyright (c) 2018-2024 The RustCrypto Project Developers<br>Copyright (c) 2018 Artyom Pavlov |
| `aes-gcm` | 0.11.1 | Apache-2.0 OR MIT | Copyright (c) 2019-2026 The RustCrypto Project Developers |
| `aho-corasick` | 1.1.5 | Unlicense OR MIT | Copyright (c) 2015 Andrew Gallant |
| `alloc-no-stdlib` | 2.0.4 | BSD-3-Clause | Copyright (c) 2016 Dropbox, Inc. |
| `alloc-stdlib` | 0.2.4 | BSD-3-Clause | Cargo.toml authors: Daniel Reiter Horn <danielrh@dropbox.com> |
| `android_system_properties` | 0.1.6 | MIT OR Apache-2.0 | Copyright 2016 Nicolas Silva<br>Copyright (c) 2013 Nicolas Silva |
| `anstream` | 1.0.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `anstyle` | 1.0.14 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `anstyle-parse` | 1.0.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `anstyle-query` | 1.1.5 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `anstyle-wincon` | 3.0.11 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `anyhow` | 1.0.104 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `assert_cmd` | 2.2.2 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `async-compression` | 0.4.54 | MIT OR Apache-2.0 | Copyright (c) 2018 the rustasync developers |
| `atk` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `atk-sys` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `atomic-waker` | 1.1.2 | Apache-2.0 OR MIT | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `autocfg` | 1.5.1 | Apache-2.0 OR MIT | Copyright (c) 2018 Josh Stone |
| `base64` | 0.21.7 | MIT OR Apache-2.0 | Copyright (c) 2015 Alice Maz |
| `base64` | 0.22.1 | MIT OR Apache-2.0 | Copyright (c) 2015 Alice Maz |
| `base64` | 0.23.1 | MIT OR Apache-2.0 | Copyright (c) 2025 Alice Maz, Marshall Pierce |
| `bit-set` | 0.11.1 | Apache-2.0 OR MIT | Copyright (c) 2023 The Rust Project Developers |
| `bit-set` | 0.8.0 | Apache-2.0 OR MIT | Copyright (c) 2023 The Rust Project Developers |
| `bit-vec` | 0.10.2 | Apache-2.0 OR MIT | Copyright (c) 2023 The Rust Project Developers |
| `bit-vec` | 0.8.0 | Apache-2.0 OR MIT | Copyright (c) 2023 The Rust Project Developers |
| `bitflags` | 1.3.2 | MIT/Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `block-buffer` | 0.10.4 | MIT OR Apache-2.0 | Copyright (c) 2018-2019 The RustCrypto Project Developers |
| `block-buffer` | 0.12.1 | MIT OR Apache-2.0 | Copyright (c) 2018-2025 The RustCrypto Project Developers |
| `block-padding` | 0.4.2 | MIT OR Apache-2.0 | Copyright (c) 2018-2025 The RustCrypto Project Developers |
| `block2` | 0.6.2 | MIT | Cargo.toml authors: Mads Marquart <mads@marquart.dk> |
| `bluer` | 0.17.4 | BSD-2-Clause | Copyright (c) 2021-2024, Sebastian Urban <surban@surban.net><br>Copyright (c) 2021-2024, BlueR contributors (see CONTRIBUTORS file)<br>Copyright (c) 2016, University of Szeged<br>Copyright (c) 2016, Attila Dusnoki <adusnoki@inf.u-szeged.hu><br>Copyright (c) 2019 - 2020, Nordic Semiconductor ASA<br>Gnomovision version 69, Copyright (C) year name of author |
| `borsh` | 1.8.1 | MIT OR Apache-2.0 | Copyright 2019 Near |
| `borsh-derive` | 1.8.1 | Apache-2.0 | Copyright 2019 Near |
| `brotli` | 8.0.4 | BSD-3-Clause AND MIT | Copyright (c) 2016 Dropbox, Inc.<br>Copyright (c) 2009, 2010, 2013-2016 by the Brotli Authors. |
| `brotli-decompressor` | 5.0.3 | BSD-3-Clause/MIT | Copyright (c) 2016 Dropbox, Inc. |
| `bstr` | 1.14.0 | MIT OR Apache-2.0 | Copyright (c) 2018-2019 Andrew Gallant |
| `bumpalo` | 3.20.4 | MIT OR Apache-2.0 | Copyright (c) 2019 Nick Fitzgerald |
| `bytemuck` | 1.25.2 | Zlib OR Apache-2.0 OR MIT | Copyright (c) 2019 Daniel "Lokathor" Gee.<br>Copyright (c) 2019 Daniel "Lokathor" Gee. |
| `byteorder` | 1.5.0 | Unlicense OR MIT | Copyright (c) 2015 Andrew Gallant |
| `bytes` | 1.12.2 | MIT | Copyright (c) 2018 Carl Lerche |
| `cairo-rs` | 0.18.5 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `cairo-sys-rs` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `camino` | 1.2.6 | MIT OR Apache-2.0 | Cargo.toml authors: Without Boats <saoirse@without.boats>, Ashley Williams <ashley666ashley@gmail.com>, Steve Klabnik <steve@steveklabnik.com>, Rain <rain@sunshowers.io> |
| `cargo_metadata` | 0.19.2 | MIT | Cargo.toml authors: Oliver Schneider <git-spam-no-reply9815368754983@oli-obk.de> |
| `cargo_toml` | 0.22.3 | Apache-2.0 OR MIT | Cargo.toml authors: Kornel <kornel@geekhood.net> |
| `cargo-platform` | 0.1.9 | MIT OR Apache-2.0 | No copyright line in the shipped license files. |
| `cbc` | 0.2.1 | MIT OR Apache-2.0 | Copyright (c) 2018-2022 RustCrypto Developers<br>Copyright (c) 2018 Artyom Pavlov |
| `cc` | 1.11.3 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `cesu8` | 1.1.0 | Apache-2.0/MIT | Cargo.toml authors: Eric Kidd <git@randomhacks.net> |
| `cfb` | 0.7.3 | MIT | Copyright (c) 2017 Matthew D. Steele |
| `cfg_aliases` | 0.2.2 | MIT | Copyright (c) 2020 Katharos Technology |
| `cfg-expr` | 0.15.8 | MIT OR Apache-2.0 | Copyright (c) 2019 Embark Studios |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `chacha20` | 0.10.2 | MIT OR Apache-2.0 | Copyright (c) 2019-2026 The RustCrypto Project Developers |
| `chrono` | 0.4.45 | MIT OR Apache-2.0 | Apache 2.0 License [2]. Copyright (c) 2014--2026, Kang Seonghoon and<br>Copyright (c) 2014, Kang Seonghoon. |
| `cipher` | 0.5.2 | MIT OR Apache-2.0 | Copyright (c) 2016-2025 RustCrypto Developers |
| `clap` | 4.6.9 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `clap_builder` | 4.6.7 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `clap_derive` | 4.6.9 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `clap_lex` | 1.1.2 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `cmov` | 0.5.4 | Apache-2.0 OR MIT | Copyright (c) 2022-2026 The RustCrypto Project Developers |
| `colorchoice` | 1.0.5 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `combine` | 4.6.9 | MIT | Copyright (c) 2015 Markus Westerlind |
| `compression-codecs` | 0.4.49 | MIT OR Apache-2.0 | Copyright (c) 2018 the rustasync developers |
| `compression-core` | 0.4.34 | MIT OR Apache-2.0 | Copyright (c) 2018 the rustasync developers |
| `const-oid` | 0.10.3 | Apache-2.0 OR MIT | Copyright (c) 2020-2026 The RustCrypto Project Developers |
| `cookie` | 0.18.2 | MIT OR Apache-2.0 | Copyright 2017 Sergio Benitez<br>Copyright 2014 Alex Chricton<br>Copyright (c) 2017 Sergio Benitez<br>Copyright (c) 2014 Alex Crichton |
| `core_detect` | 1.0.0 | MIT/Apache-2.0 | Copyright (c) 2017-2020 The Rust Project Developers |
| `core-foundation` | 0.10.1 | MIT OR Apache-2.0 | Copyright (c) 2012-2013 Mozilla Foundation |
| `core-foundation-sys` | 0.8.7 | MIT OR Apache-2.0 | Copyright (c) 2012-2013 Mozilla Foundation |
| `core-graphics` | 0.25.0 | MIT OR Apache-2.0 | Copyright (c) 2012-2013 Mozilla Foundation |
| `core-graphics-types` | 0.2.0 | MIT OR Apache-2.0 | Copyright (c) 2012-2013 Mozilla Foundation |
| `cpubits` | 0.1.1 | MIT OR Apache-2.0 | Copyright (c) 2023-2026 The RustCrypto Project Developers |
| `cpufeatures` | 0.2.17 | MIT OR Apache-2.0 | Copyright (c) 2020-2025 The RustCrypto Project Developers |
| `cpufeatures` | 0.3.1 | MIT OR Apache-2.0 | Copyright (c) 2020-2026 The RustCrypto Project Developers |
| `crc32fast` | 1.5.5 | MIT OR Apache-2.0 | Copyright (c) 2018 Sam Rijs, Alex Crichton and contributors |
| `crossbeam-channel` | 0.5.17 | MIT OR Apache-2.0 | Copyright (c) 2019 The Crossbeam Project Developers<br>Copyright (c) 2009 The Go Authors. All rights reserved. |
| `crossbeam-utils` | 0.8.23 | MIT OR Apache-2.0 | Copyright (c) 2019 The Crossbeam Project Developers |
| `crypto-common` | 0.1.7 | MIT OR Apache-2.0 | Copyright (c) 2021 RustCrypto Developers |
| `crypto-common` | 0.2.2 | MIT OR Apache-2.0 | Copyright (c) 2021-2026 RustCrypto Developers |
| `cssparser` | 0.36.0 | MPL-2.0 | Cargo.toml authors: Simon Sapin <simon.sapin@exyr.org> |
| `cssparser-macros` | 0.6.1 | MPL-2.0 | Cargo.toml authors: Simon Sapin <simon.sapin@exyr.org> |
| `ctor` | 0.8.0 | Apache-2.0 OR MIT | Cargo.toml authors: Matt Mastracci <matthew@mastracci.com> |
| `ctor-proc-macro` | 0.0.7 | Apache-2.0 OR MIT | Cargo.toml authors: Matt Mastracci <matthew@mastracci.com> |
| `ctr` | 0.10.1 | MIT OR Apache-2.0 | Copyright (c) 2018-2022 RustCrypto Developers<br>Copyright (c) 2018 Artyom Pavlov |
| `ctutils` | 0.4.2 | Apache-2.0 OR MIT | Copyright (c) 2025-2026 The RustCrypto Project Developers |
| `custom_debug` | 0.6.2 | Apache-2.0 OR MIT | Cargo.toml authors: panicbit <panicbit.dev@gmail.com> |
| `custom_debug_derive` | 0.6.2 | Apache-2.0 OR MIT | Cargo.toml authors: panicbit <panicbit.dev@gmail.com> |
| `darling` | 0.20.11 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling` | 0.21.3 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling` | 0.24.1 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling_core` | 0.20.11 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling_core` | 0.21.3 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling_core` | 0.24.1 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling_macro` | 0.20.11 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling_macro` | 0.21.3 | MIT | Copyright (c) 2017 Ted Driggs |
| `darling_macro` | 0.24.1 | MIT | Copyright (c) 2017 Ted Driggs |
| `dbus` | 0.9.12 | Apache-2.0/MIT | Copyright 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors<br>Copyright (c) 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors |
| `dbus-crossroads` | 0.5.3 | Apache-2.0/MIT | Copyright 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors<br>Copyright (c) 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors |
| `dbus-tokio` | 0.7.6 | Apache-2.0/MIT | Copyright 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors<br>Copyright (c) 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors |
| `deranged` | 0.5.9 | MIT OR Apache-2.0 | Copyright 2024 Jacob Pratt et al.<br>Copyright (c) 2024 Jacob Pratt et al. |
| `derive_more` | 2.1.1 | MIT | Copyright (c) 2016 Jelte Fennema |
| `derive_more-impl` | 2.1.1 | MIT | Copyright (c) 2016 Jelte Fennema |
| `difflib` | 0.4.0 | MIT | Cargo.toml authors: Dima Kudosh <dimakudosh@gmail.com> |
| `digest` | 0.10.7 | MIT OR Apache-2.0 | Copyright (c) 2017 Artyom Pavlov |
| `digest` | 0.11.3 | MIT OR Apache-2.0 | Copyright (c) 2017-2025 RustCrypto Developers<br>Copyright (c) 2017 Artyom Pavlov |
| `directories` | 6.0.0 | MIT OR Apache-2.0 | Copyright (c) 2018 directories-rs contributors |
| `dirs` | 6.0.0 | MIT OR Apache-2.0 | Copyright (c) 2018-2019 dirs-rs contributors |
| `dirs-sys` | 0.5.0 | MIT OR Apache-2.0 | Copyright (c) 2018-2019 dirs-rs contributors |
| `dispatch2` | 0.3.1 | Zlib OR Apache-2.0 OR MIT | Cargo.toml authors: Mads Marquart <mads@marquart.dk>, Mary <mary@mary.zone> |
| `displaydoc` | 0.2.7 | MIT OR Apache-2.0 | Cargo.toml authors: Jane Lusby <jlusby@yaah.dev> |
| `dlopen2` | 0.8.2 | MIT | Cargo.toml authors: Szymon Wieloch <szymon.wieloch@gmail.com>, Ahmed Masud <ahmed.masud@saf.ai>, OpenByte <development.openbyte@gmail.com> |
| `dlopen2_derive` | 0.4.3 | MIT | Cargo.toml authors: Szymon Wieloch <szymon.wieloch@gmail.com>, OpenByte <development.openbyte@gmail.com> |
| `dom_query` | 0.27.0 | MIT | Copyright (c) 2023 Mykola Humanov |
| `dpi` | 0.1.2 | Apache-2.0 AND MIT | Copyright (c) 2018 Jorge Aparicio<br>Copyright © 2005-2020 Rich Felker, et al.<br>Copyright © 1993,2004 Sun Microsystems or<br>Copyright © 2003-2011 David Schultz or<br>Copyright © 2003-2009 Steven G. Kargl or<br>Copyright © 2003-2009 Bruce D. Evans or<br>Copyright © 2008 Stephen L. Moshier or<br>Copyright © 2017-2018 Arm Limited |
| `dtoa` | 1.0.11 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `dtoa-short` | 0.3.5 | MPL-2.0 | Cargo.toml authors: Xidorn Quan <me@upsuper.org> |
| `dtor` | 0.3.0 | Apache-2.0 OR MIT | Cargo.toml authors: Matt Mastracci <matthew@mastracci.com> |
| `dtor-proc-macro` | 0.0.6 | Apache-2.0 OR MIT | Cargo.toml authors: Matt Mastracci <matthew@mastracci.com> |
| `dunce` | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | Cargo.toml authors: Kornel <kornel@geekhood.net> |
| `dyn-clone` | 1.0.20 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `embed_plist` | 1.2.2 | MIT OR Apache-2.0 | Copyright (c) 2020 Nikolai Vazquez |
| `embed-resource` | 3.0.12 | MIT | Copyright (c) 2017 nabijaczleweli |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT | Copyright (c) 2016--2023 |
| `erased-serde` | 0.4.11 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `errno` | 0.3.15 | MIT OR Apache-2.0 | Copyright (c) 2014 Chris Wong |
| `fallible-iterator` | 0.3.0 | MIT/Apache-2.0 | Copyright (c) 2015 The rust-openssl-verify Developers |
| `fallible-streaming-iterator` | 0.1.9 | MIT/Apache-2.0 | Copyright (c) 2016 The fallible-streaming-iterator Developers |
| `fastrand` | 2.5.0 | Apache-2.0 OR MIT | Cargo.toml authors: Stjepan Glavina <stjepang@gmail.com> |
| `fdeflate` | 0.3.7 | MIT OR Apache-2.0 | Cargo.toml authors: The image-rs Developers |
| `field-offset` | 0.3.6 | MIT OR Apache-2.0 | Copyright (c) 2016-2021 Diggory Blake, and other contributors. |
| `find-msvc-tools` | 0.1.15 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | Copyright (c) 2014-2026 Alex Crichton |
| `float-cmp` | 0.10.0 | MIT | Copyright (c) 2014-2020 Optimal Computing (NZ) Ltd |
| `fnv` | 1.0.7 | Apache-2.0 / MIT | Copyright (c) 2017 Contributors |
| `foldhash` | 0.2.0 | Zlib | Copyright (c) 2024 Orson Peters |
| `foreign-types` | 0.5.0 | MIT/Apache-2.0 | Copyright (c) 2017 The foreign-types Developers |
| `foreign-types-macros` | 0.2.4 | MIT/Apache-2.0 | Copyright (c) 2017 The foreign-types Developers |
| `foreign-types-shared` | 0.3.1 | MIT/Apache-2.0 | Copyright (c) 2017 The foreign-types Developers |
| `form_urlencoded` | 1.2.3 | MIT OR Apache-2.0 | Copyright (c) 2013-2016 The rust-url developers |
| `futures` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-channel` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-core` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-executor` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-io` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-macro` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-sink` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-task` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `futures-util` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors<br>Copyright (c) 2016 Alex Crichton<br>Copyright (c) 2017 The Tokio Authors |
| `gdk` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gdk-pixbuf` | 0.18.5 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gdk-pixbuf-sys` | 0.18.0 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gdk-sys` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gdkwayland-sys` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gdkx11` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gdkx11-sys` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `generic-array` | 0.14.7 | MIT | Copyright (c) 2015 Bartłomiej Kamiński |
| `getrandom` | 0.2.17 | MIT OR Apache-2.0 | Copyright (c) 2018-2024 The rust-random Project Developers<br>Copyright (c) 2014 The Rust Project Developers |
| `getrandom` | 0.3.4 | MIT OR Apache-2.0 | Copyright (c) 2018-2025 The rust-random Project Developers<br>Copyright (c) 2014 The Rust Project Developers |
| `getrandom` | 0.4.3 | MIT OR Apache-2.0 | Copyright (c) 2018-2026 The rust-random Project Developers<br>Copyright (c) 2014 The Rust Project Developers |
| `ghash` | 0.6.0 | Apache-2.0 OR MIT | Copyright (c) 2019-2026 The RustCrypto Project Developers |
| `gio` | 0.18.4 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gio-sys` | 0.18.1 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `glib` | 0.18.5 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `glib-macros` | 0.18.5 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `glib-sys` | 0.18.1 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `glob` | 0.3.4 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `gobject-sys` | 0.18.0 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gtk` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gtk-sys` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `gtk3-macros` | 0.18.2 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `hashbrown` | 0.12.3 | MIT OR Apache-2.0 | Copyright (c) 2016 Amanieu d'Antras |
| `hashbrown` | 0.17.2 | MIT OR Apache-2.0 | Copyright (c) 2016 Amanieu d'Antras |
| `hashlink` | 0.12.2 | MIT OR Apache-2.0 | This work is derived in part from the `linked-hash-map` crate, Copyright (c) |
| `heck` | 0.4.1 | MIT OR Apache-2.0 | Copyright (c) 2015 The Rust Project Developers |
| `heck` | 0.5.0 | MIT OR Apache-2.0 | Copyright (c) 2015 The Rust Project Developers |
| `hex` | 0.4.3 | MIT OR Apache-2.0 | Copyright (c) 2013-2014 The Rust Project Developers.<br>Copyright (c) 2015-2020 The rust-hex Developers |
| `hkdf` | 0.13.0 | MIT OR Apache-2.0 | Copyright (c) 2015-2018 Vlad Filippov<br>Copyright (c) 2018-2021 RustCrypto Developers |
| `hmac` | 0.13.0 | MIT OR Apache-2.0 | Copyright (c) 2017 Artyom Pavlov |
| `html5ever` | 0.38.0 | MIT OR Apache-2.0 | Copyright (c) 2014 The html5ever Project Developers |
| `http` | 1.5.0 | MIT OR Apache-2.0 | Copyright 2017 http-rs authors<br>Copyright (c) 2017 http-rs authors |
| `http-body` | 1.1.0 | MIT | Copyright (c) 2019-2026 Sean McArthur & Hyper Contributors |
| `http-body-util` | 0.1.5 | MIT | Copyright (c) 2019-2026 Sean McArthur & Hyper Contributors |
| `httparse` | 1.10.1 | MIT OR Apache-2.0 | Copyright (c) 2015-2025 Sean McArthur |
| `hybrid-array` | 0.4.15 | MIT OR Apache-2.0 | Copyright (c) 2022-2026 The RustCrypto Project Developers |
| `hyper` | 1.12.0 | MIT | Copyright (c) 2014-2026 Sean McArthur |
| `hyper-rustls` | 0.27.10 | Apache-2.0 OR ISC OR MIT | Copyright (c) 2016, Joseph Birr-Pixton <jpixton@gmail.com><br>Copyright (c) 2016 Joseph Birr-Pixton <jpixton@gmail.com> |
| `hyper-util` | 0.1.21 | MIT | Copyright (c) 2023-2025 Sean McArthur |
| `iana-time-zone` | 0.1.65 | MIT OR Apache-2.0 | Copyright 2020 Andrew Straw<br>Copyright (c) 2020 Andrew D. Straw |
| `iana-time-zone-haiku` | 0.1.2 | MIT OR Apache-2.0 | Copyright 2020 Andrew Straw<br>Copyright (c) 2020 Andrew D. Straw |
| `ico` | 0.5.0 | MIT | Copyright (c) 2018 Matthew D. Steele |
| `icu_collections` | 2.1.1 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `icu_locale_core` | 2.1.1 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `icu_normalizer` | 2.1.1 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `icu_normalizer_data` | 2.1.1 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `icu_properties` | 2.1.2 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `icu_properties_data` | 2.1.2 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `icu_provider` | 2.1.1 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `ident_case` | 1.0.1 | MIT/Apache-2.0 | Cargo.toml authors: Ted Driggs <ted.driggs@outlook.com> |
| `idna` | 1.1.0 | MIT OR Apache-2.0 | Copyright (c) 2013-2025 The rust-url developers |
| `idna_adapter` | 1.2.1 | Apache-2.0 OR MIT | Copyright (c) The rust-url developers |
| `indexmap` | 1.9.3 | Apache-2.0 OR MIT | Copyright (c) 2016--2017 |
| `indexmap` | 2.14.2 | Apache-2.0 OR MIT | Copyright (c) 2016--2017 |
| `infer` | 0.19.0 | MIT | Copyright (c) 2019 Bojan |
| `Inflector` | 0.11.4 | BSD-2-Clause | Cargo.toml authors: Josh Teeter<joshteeter@gmail.com> |
| `inout` | 0.2.6 | MIT OR Apache-2.0 | Copyright (c) 2022-2025 The RustCrypto Project Developers<br>Copyright (c) 2022 Artyom Pavlov |
| `ipnet` | 2.12.2 | MIT OR Apache-2.0 | Copyright 2017 Juniper Networks, Inc.<br>Copyright 2017 Juniper Networks, Inc. |
| `is_terminal_polyfill` | 1.70.2 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `javascriptcore-rs` | 1.1.2 | MIT | Copyright (c) 2013-2021, The Gtk-rs Project Developers.<br>Copyright (c) 2021, Tauri Programme within The Commons Conservancy. |
| `javascriptcore-rs-sys` | 1.1.1 | MIT | Copyright (c) 2013-2017, The Gtk-rs Project Developers. |
| `jni` | 0.21.1 | MIT/Apache-2.0 | Copyright (c) 2016 Prevoty, Inc. and jni-rs contributors |
| `jni-sys` | 0.3.1 | MIT OR Apache-2.0 | Copyright (c) 2015 The rust-jni-sys Developers |
| `jni-sys` | 0.4.1 | MIT OR Apache-2.0 | Copyright (c) 2015 The rust-jni-sys Developers |
| `jni-sys-macros` | 0.4.1 | MIT OR Apache-2.0 | Cargo.toml authors: Robert Bragg <robert@sixbynine.org> |
| `js-sys` | 0.3.107 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `json-patch` | 3.0.1 | MIT/Apache-2.0 | Copyright (c) 2017 Ivan Dubrov |
| `jsonptr` | 0.6.3 | MIT OR Apache-2.0 | Copyright 2024 Chance Dinkins<br>Copyright (c) 2022 Chance Dinkins |
| `keyboard-types` | 0.7.0 | MIT OR Apache-2.0 | Copyright (c) 2017 Pyfisch |
| `lazy_static` | 1.5.1 | MIT OR Apache-2.0 | Cargo.toml authors: Marvin Löbel <loebel.marvin@gmail.com> |
| `libappindicator` | 0.9.0 | Apache-2.0 OR MIT | Copyright (c) 2017-2021 qDot<br>Copyright (c) 2021 Tauri Apps Contributors |
| `libappindicator-sys` | 0.9.0 | Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | Copyright (c) The Rust Project Developers |
| `libdbus-sys` | 0.2.7 | Apache-2.0/MIT | Copyright 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors<br>Copyright (c) 2014-2018 David Henningsson <diwic@ubuntu.com> and other contributors |
| `libloading` | 0.7.4 | ISC | Copyright © 2015, Simonas Kazlauskas |
| `libredox` | 0.1.25 | MIT | Copyright (c) 2023 4lDO2 |
| `libsqlite3-sys` | 0.39.1 | MIT | Copyright (c) 2014 The rusqlite developers |
| `linux-raw-sys` | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Cargo.toml authors: Dan Gohman <dev@sunfishcode.online> |
| `litemap` | 0.8.3 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `lock_api` | 0.4.14 | MIT OR Apache-2.0 | Copyright (c) 2016 The Rust Project Developers |
| `log` | 0.4.35 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `lru-slab` | 0.1.3 | MIT OR Apache-2.0 OR Zlib | Copyright (c) 2024 The lru-slab Developers<br>Copyright (c) 2024 The lru-slab Developers |
| `macaddr` | 1.0.1 | Apache-2.0 OR MIT | Copyright 2019-NOW svartalf <https://svartalf.info><br>Copyright 2019-NOW svartalf <https://svartalf.info> |
| `markup5ever` | 0.38.0 | MIT OR Apache-2.0 | Copyright (c) 2014 The html5ever Project Developers |
| `matchers` | 0.2.0 | MIT | Copyright (c) 2019 Eliza Weisman |
| `memchr` | 2.8.3 | Unlicense OR MIT | Copyright (c) 2015 Andrew Gallant |
| `memoffset` | 0.9.1 | MIT | Copyright (c) 2017 Gilad Naaman |
| `mime` | 0.3.18 | MIT OR Apache-2.0 | Copyright (c) 2014 Sean McArthur |
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 | Copyright 2013-2014 RAD Game Tools and Valve Software<br>Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC<br>Copyright (c) 2017 Frommi<br>Copyright (c) 2017-2024 oyvindln<br>Copyright 2013-2014 RAD Game Tools and Valve Software<br>Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC<br>Copyright (c) 2017 Frommi<br>Copyright (c) 2017-2024 oyvindln<br>Copyright 2013-2014 RAD Game Tools and Valve Software<br>Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC<br>Copyright (c) 2020 Frommi<br>Copyright (c) 2017-2024 oyvindln |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | Copyright 2013-2014 RAD Game Tools and Valve Software<br>Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC<br>Copyright (c) 2017 Frommi<br>Copyright (c) 2017-2024 oyvindln<br>Copyright 2013-2014 RAD Game Tools and Valve Software<br>Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC<br>Copyright (c) 2017 Frommi<br>Copyright (c) 2017-2024 oyvindln<br>Copyright 2013-2014 RAD Game Tools and Valve Software<br>Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC<br>Copyright (c) 2020 Frommi<br>Copyright (c) 2017-2024 oyvindln |
| `mio` | 1.2.5 | MIT | Copyright (c) 2014 Carl Lerche and other MIO contributors |
| `muda` | 0.19.3 | Apache-2.0 OR MIT | Copyright (c) 2022-2022 Tauri Programme within The Commons Conservancy<br>PackageCopyrightText: 2020-2022, The Tauri Programme in the Commons Conservancy |
| `ndk` | 0.9.0 | MIT OR Apache-2.0 | Cargo.toml authors: The Rust Mobile contributors |
| `ndk-sys` | 0.6.0+11769913 | MIT OR Apache-2.0 | Cargo.toml authors: The Rust Windowing contributors |
| `new_debug_unreachable` | 1.0.6 | MIT | Copyright (c) 2015 Jonathan Reem |
| `nix` | 0.29.0 | MIT | Copyright (c) 2015 Carl Lerche + nix-rust Authors |
| `normalize-line-endings` | 0.3.0 | Apache-2.0 | Cargo.toml authors: Richard Dodd <richdodj@gmail.com> |
| `nu-ansi-term` | 0.50.3 | MIT | Copyright (c) 2014 Benjamin Sago<br>Copyright (c) 2021-2022 The Nushell Project Developers |
| `num_enum` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | Copyright (c) 2018, Daniel Wagner-Hall |
| `num_enum_derive` | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | Copyright (c) 2018, Daniel Wagner-Hall |
| `num-conv` | 0.1.0 | MIT OR Apache-2.0 | Copyright 2023 Jacob Pratt<br>Copyright (c) 2023 Jacob Pratt |
| `num-derive` | 0.4.2 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `num-traits` | 0.2.19 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `objc2` | 0.6.5 | MIT | Cargo.toml authors: Mads Marquart <mads@marquart.dk> |
| `objc2-app-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-cloud-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-core-data` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-core-foundation` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-core-graphics` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-core-image` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-core-location` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-core-text` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-encode` | 4.1.0 | MIT | Cargo.toml authors: Mads Marquart <mads@marquart.dk> |
| `objc2-exception-helper` | 0.1.1 | Zlib OR Apache-2.0 OR MIT | Cargo.toml authors: Mads Marquart <mads@marquart.dk> |
| `objc2-foundation` | 0.3.2 | MIT | No copyright line in the shipped license files. |
| `objc2-io-surface` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-quartz-core` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-ui-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-user-notifications` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `objc2-web-kit` | 0.3.2 | Zlib OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 | Cargo.toml authors: Aleksey Kladov <aleksey.kladov@gmail.com> |
| `once_cell_polyfill` | 1.70.2 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `option-ext` | 0.2.0 | MPL-2.0 | Cargo.toml authors: Simon Ochsenreither <simon@ochsenreither.de> |
| `pango` | 0.18.3 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `pango-sys` | 0.18.0 | MIT | Cargo.toml authors: The gtk-rs Project Developers |
| `parking_lot` | 0.12.5 | MIT OR Apache-2.0 | Copyright (c) 2016 The Rust Project Developers |
| `parking_lot_core` | 0.9.12 | MIT OR Apache-2.0 | Copyright (c) 2016 The Rust Project Developers |
| `paste` | 1.0.15 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `pbkdf2` | 0.13.0 | MIT OR Apache-2.0 | Copyright (c) 2017 Artyom Pavlov<br>Copyright (c) 2018-2023 The RustCrypto Project Developers |
| `percent-encoding` | 2.3.2 | MIT OR Apache-2.0 | Copyright (c) 2013-2025 The rust-url developers |
| `phf` | 0.13.1 | MIT | Copyright (c) 2014-2022 Steven Fackler, Yuki Okushi |
| `phf_codegen` | 0.13.1 | MIT | Copyright (c) 2014-2022 Steven Fackler, Yuki Okushi |
| `phf_generator` | 0.13.1 | MIT | Copyright (c) 2014-2022 Steven Fackler, Yuki Okushi |
| `phf_macros` | 0.13.1 | MIT | Copyright (c) 2014-2022 Steven Fackler, Yuki Okushi |
| `phf_shared` | 0.13.1 | MIT | Copyright (c) 2014-2022 Steven Fackler, Yuki Okushi |
| `pin-project` | 1.2.0 | Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `pin-project-internal` | 1.2.0 | Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `pin-project-lite` | 0.2.18 | Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `pkg-config` | 0.3.34 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `plist` | 1.8.0 | MIT | Copyright (c) 2015 Edward Barnard |
| `png` | 0.17.16 | MIT OR Apache-2.0 | Copyright (c) 2015 nwin |
| `png` | 0.18.1 | MIT OR Apache-2.0 | Copyright (c) 2015 nwin |
| `polyval` | 0.7.3 | Apache-2.0 OR MIT | Copyright (c) 2019-2026 The RustCrypto Project Developers |
| `potential_utf` | 0.1.6 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `powerfmt` | 0.2.1 | MIT OR Apache-2.0 | Copyright 2023 Jacob Pratt et al.<br>Copyright (c) 2023 Jacob Pratt et al. |
| `ppv-lite86` | 0.2.21 | MIT OR Apache-2.0 | Copyright 2019 The CryptoCorrosion Contributors<br>Copyright (c) 2019 The CryptoCorrosion Contributors |
| `precomputed-hash` | 0.1.1 | MIT | Copyright (c) 2017 Emilio Cobos Álvarez |
| `predicates` | 3.1.4 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `predicates-core` | 1.0.10 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `predicates-tree` | 1.0.13 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `proc-macro-crate` | 1.3.1 | MIT OR Apache-2.0 | Cargo.toml authors: Bastian Köcher <git@kchr.de> |
| `proc-macro-crate` | 2.0.2 | MIT OR Apache-2.0 | Cargo.toml authors: Bastian Köcher <git@kchr.de> |
| `proc-macro-crate` | 3.5.0 | MIT OR Apache-2.0 | Cargo.toml authors: Bastian Köcher <git@kchr.de> |
| `proc-macro-error` | 1.0.4 | MIT OR Apache-2.0 | Copyright 2019-2020 CreepySkeleton <creepy-skeleton@yandex.ru><br>Copyright (c) 2019-2020 CreepySkeleton |
| `proc-macro-error-attr` | 1.0.4 | MIT OR Apache-2.0 | Copyright 2019-2020 CreepySkeleton <creepy-skeleton@yandex.ru><br>Copyright (c) 2019-2020 CreepySkeleton |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com>, Alex Crichton <alex@alexcrichton.com> |
| `proptest` | 1.12.0 | MIT OR Apache-2.0 | Copyright (c) 2016 FullContact, Inc |
| `quick-error` | 1.2.3 | MIT/Apache-2.0 | Copyright (c) 2015 The quick-error Developers |
| `quick-xml` | 0.38.4 | MIT | Copyright (c) 2016 Johann Tuffe |
| `quinn` | 0.11.12 | MIT OR Apache-2.0 | Copyright (c) 2018 The quinn Developers |
| `quinn-proto` | 0.11.19 | MIT OR Apache-2.0 | Copyright (c) 2018 The quinn Developers |
| `quinn-udp` | 0.5.16 | MIT OR Apache-2.0 | Copyright (c) 2018 The quinn Developers |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `r-efi` | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | No copyright line in the shipped license files. |
| `r-efi` | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | No copyright line in the shipped license files. |
| `rand` | 0.10.4 | MIT OR Apache-2.0 | Copyright 2018 Developers of the Rand project<br>Copyright (c) 2014 The Rust Project Developers |
| `rand_chacha` | 0.10.0 | MIT OR Apache-2.0 | Copyright 2018 Developers of the Rand project<br>Copyright (c) 2014 The Rust Project Developers |
| `rand_core` | 0.10.1 | MIT OR Apache-2.0 | Copyright (c) 2018-2026 The Rand Project Developers |
| `rand_pcg` | 0.10.3 | MIT OR Apache-2.0 | Copyright (c) 2014-2017 Melissa O'Neill and PCG Project contributors<br>Copyright 2018 Developers of the Rand project |
| `rand_xorshift` | 0.5.0 | MIT OR Apache-2.0 | Copyright 2018 Developers of the Rand project<br>Copyright (c) 2014 The Rust Project Developers |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | Copyright (c) 2019 Osspial<br>Copyright (c) 2020 Osspial |
| `redox_syscall` | 0.5.18 | MIT | Copyright (c) 2017 Redox OS Developers |
| `redox_users` | 0.5.3 | MIT | Copyright (c) 2017 Jose Narvaez |
| `ref-cast` | 1.0.27 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `ref-cast-impl` | 1.0.27 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `regex` | 1.13.2 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `regex-automata` | 0.4.19 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `regex-syntax` | 0.8.12 | MIT OR Apache-2.0 | Copyright (c) 2014 The Rust Project Developers |
| `reqwest` | 0.12.28 | MIT OR Apache-2.0 | Copyright 2016 Sean McArthur<br>Copyright (c) 2016-2025 Sean McArthur |
| `reqwest` | 0.13.5 | MIT OR Apache-2.0 | Copyright 2016 Sean McArthur<br>Copyright (c) 2016-2026 Sean McArthur |
| `ring` | 0.17.14 | Apache-2.0 AND ISC | Copyright (c) 2009 The Go Authors. All rights reserved.<br>Copyright 2015 The Chromium Authors. All rights reserved.<br>Copyright 2015-2025 Brian Smith. |
| `rsqlite-vfs` | 0.2.0 | MIT | No copyright line in the shipped license files. |
| `rusqlite` | 0.41.1 | MIT | Copyright (c) 2014 The rusqlite developers |
| `rusqlite_migration` | 2.7.0 | Apache-2.0 | Cargo.toml authors: Clément Joly <foss@131719.xyz> |
| `rustc_version` | 0.4.1 | MIT OR Apache-2.0 | Copyright (c) 2016 The Rust Project Developers |
| `rustc-hash` | 2.1.3 | Apache-2.0 OR MIT | Cargo.toml authors: The Rust Project Developers |
| `rustix` | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Cargo.toml authors: Dan Gohman <dev@sunfishcode.online>, Jakub Konka <kubkon@jakubkonka.com> |
| `rustls` | 0.23.46 | Apache-2.0 OR ISC OR MIT | Copyright (c) 2016, Joseph Birr-Pixton <jpixton@gmail.com><br>Copyright (c) 2016 Joseph Birr-Pixton <jpixton@gmail.com> |
| `rustls-pki-types` | 1.16.0 | MIT OR Apache-2.0 | Copyright 2023 Dirkjan Ochtman<br>Copyright (c) 2023 Dirkjan Ochtman <dirkjan@ochtman.nl> |
| `rustls-webpki` | 0.103.17 | ISC | Copyright 2015 Brian Smith. |
| `rustversion` | 1.0.23 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `rusty-fork` | 0.3.1 | MIT/Apache-2.0 | Copyright (c) 2016 FullContact, Inc |
| `ryu` | 1.0.23 | Apache-2.0 OR BSL-1.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `same-file` | 1.0.6 | Unlicense/MIT | Copyright (c) 2017 Andrew Gallant |
| `schemars` | 0.8.22 | MIT | Copyright (c) 2019 Graham Esau |
| `schemars` | 0.9.0 | MIT | Copyright (c) 2019 Graham Esau |
| `schemars` | 1.2.3 | MIT | Copyright (c) 2019 Graham Esau |
| `schemars_derive` | 0.8.22 | MIT | Copyright (c) 2019 Graham Esau |
| `scopeguard` | 1.2.0 | MIT OR Apache-2.0 | Copyright (c) 2016-2019 Ulrik Sverdrup "bluss" and scopeguard developers |
| `selectors` | 0.36.1 | MPL-2.0 | Cargo.toml authors: The Servo Project Developers |
| `semver` | 1.0.28 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `serde` | 1.0.229 | MIT OR Apache-2.0 | Cargo.toml authors: Erick Tryzelaar <erick.tryzelaar@gmail.com>, David Tolnay <dtolnay@gmail.com> |
| `serde_core` | 1.0.229 | MIT OR Apache-2.0 | Cargo.toml authors: Erick Tryzelaar <erick.tryzelaar@gmail.com>, David Tolnay <dtolnay@gmail.com> |
| `serde_derive` | 1.0.229 | MIT OR Apache-2.0 | Cargo.toml authors: Erick Tryzelaar <erick.tryzelaar@gmail.com>, David Tolnay <dtolnay@gmail.com> |
| `serde_derive_internals` | 0.29.1 | MIT OR Apache-2.0 | Cargo.toml authors: Erick Tryzelaar <erick.tryzelaar@gmail.com>, David Tolnay <dtolnay@gmail.com> |
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | No copyright line in the shipped license files. |
| `serde_repr` | 0.1.21 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `serde_spanned` | 0.6.9 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `serde_spanned` | 1.1.3 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `serde_urlencoded` | 0.7.1 | MIT/Apache-2.0 | Copyright (c) 2016 Anthony Ramine |
| `serde_with` | 3.17.0 | MIT OR Apache-2.0 | Copyright (c) 2015 |
| `serde_with_macros` | 3.17.0 | MIT OR Apache-2.0 | Copyright (c) 2015 |
| `serde-untagged` | 0.1.9 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `serialize-to-javascript` | 0.1.2 | MIT OR Apache-2.0 | Copyright (c) 2021 Chip Reed |
| `serialize-to-javascript-impl` | 0.1.2 | MIT OR Apache-2.0 | Copyright (c) 2021 Chip Reed |
| `servo_arc` | 0.4.3 | MIT OR Apache-2.0 | Cargo.toml authors: The Servo Project Developers |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | Copyright (c) 2006-2009 Graydon Hoare<br>Copyright (c) 2009-2013 Mozilla Foundation<br>Copyright (c) 2016 Artyom Pavlov |
| `sha2` | 0.11.1 | MIT OR Apache-2.0 | Copyright (c) 2016-2026 The RustCrypto Project Developers<br>Copyright (c) 2016 Artyom Pavlov<br>Copyright (c) 2009-2013 Mozilla Foundation<br>Copyright (c) 2006-2009 Graydon Hoare |
| `sharded-slab` | 0.1.7 | MIT | Copyright (c) 2019 Eliza Weisman |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | Copyright 2015 Nicholas Allegra (comex).<br>Copyright (c) 2015 Nicholas Allegra (comex). |
| `signal-hook-registry` | 1.4.8 | MIT OR Apache-2.0 | Copyright (c) 2017 tokio-jsonrpc developers |
| `simd-adler32` | 0.3.10 | MIT | Copyright (c) [2021] [Marvin Countryman] |
| `siphasher` | 1.0.4 | MIT OR Apache-2.0 | Copyright 2012-2016 The Rust Project Developers.<br>Copyright 2016-2026 Frank Denis. |
| `slab` | 0.4.12 | MIT | Copyright (c) 2019 Carl Lerche |
| `smallvec` | 1.16.6 | MIT OR Apache-2.0 | Copyright (c) 2018 The Servo Project Developers |
| `socket2` | 0.6.5 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `softbuffer` | 0.4.8 | MIT OR Apache-2.0 | Copyright 2022 Kirill Chibisov<br>Copyright 2022 Kirill Chibisov |
| `soup3` | 0.5.0 | MIT | Copyright (c) 2013-2017, The Gtk-rs Project Developers. |
| `soup3-sys` | 0.5.0 | MIT | Copyright (c) 2013-2017, The Gtk-rs Project Developers. |
| `specta` | 2.0.0-rc.28 | MIT | Cargo.toml authors: Oscar Beaumont <oscar@otbeaumont.me> |
| `specta-macros` | 2.0.0-rc.28 | MIT | Cargo.toml authors: Oscar Beaumont <oscar@otbeaumont.me> |
| `specta-serde` | 0.0.15 | MIT | Cargo.toml authors: Oscar Beaumont <oscar@otbeaumont.me> |
| `specta-typescript` | 0.0.15 | MIT | Cargo.toml authors: Oscar Beaumont <oscar@otbeaumont.me> |
| `specta-util` | 0.0.15 | MIT | Cargo.toml authors: Oscar Beaumont <oscar@otbeaumont.me> |
| `sqlite-wasm-rs` | 0.6.3 | MIT | Copyright (c) 2024 Spxg |
| `stable_deref_trait` | 1.2.1 | MIT OR Apache-2.0 | Copyright (c) 2017 Robert Grosse |
| `string_cache` | 0.9.0 | MIT OR Apache-2.0 | Copyright (c) 2012-2013 Mozilla Foundation |
| `string_cache_codegen` | 0.6.1 | MIT OR Apache-2.0 | Copyright (c) 2012-2013 Mozilla Foundation |
| `strsim` | 0.11.1 | MIT | Copyright (c) 2015 Danny Guo<br>Copyright (c) 2016 Titus Wormer <tituswormer@gmail.com><br>Copyright (c) 2018 Akash Kurdekar |
| `strum` | 0.26.3 | MIT | Copyright (c) 2019 Peter Glotfelty |
| `strum_macros` | 0.26.4 | MIT | Copyright (c) 2019 Peter Glotfelty |
| `subtle` | 2.6.1 | BSD-3-Clause | Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence. All rights reserved.<br>Copyright (c) 2016-2024 Isis Agora Lovecruft. All rights reserved. |
| `swift-rs` | 1.0.9 | MIT OR Apache-2.0 | Copyright 2023 The swift-rs developers<br>Copyright (c) 2023 The swift-rs Developers |
| `syn` | 1.0.109 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `sync_wrapper` | 1.0.2 | Apache-2.0 | Cargo.toml authors: Actyx AG <developer@actyx.io> |
| `synstructure` | 0.13.2 | MIT | Copyright 2016 Nika Layzell |
| `synstructure` | 0.14.0 | MIT | Copyright 2016 Nika Layzell |
| `system-deps` | 6.2.2 | MIT OR Apache-2.0 | Cargo.toml authors: Guillaume Desmottes <guillaume.desmottes@collabora.com>, Josh Triplett <josh@joshtriplett.org> |
| `tao` | 0.35.3 | Apache-2.0 | PackageCopyrightText: 2021-2023, The Tauri Programme in the Commons Conservancy |
| `tao-macros` | 0.1.4 | MIT OR Apache-2.0 | Copyright (c) 2022 - Present Tauri Apps Contributors<br>PackageCopyrightText: 2020-2023, The Tauri Programme in the Commons Conservancy |
| `target-lexicon` | 0.12.16 | Apache-2.0 WITH LLVM-exception | Cargo.toml authors: Dan Gohman <sunfish@mozilla.com> |
| `tauri` | 2.11.6 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors |
| `tauri-build` | 2.6.3 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors |
| `tauri-codegen` | 2.6.3 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors |
| `tauri-macros` | 2.6.3 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors |
| `tauri-runtime` | 2.11.3 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors |
| `tauri-runtime-wry` | 2.11.4 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors |
| `tauri-specta` | 2.0.0-rc.29 | MIT | Copyright (c) 2022 Oscar Beaumont |
| `tauri-specta-macros` | 2.0.0-rc.29 | MIT | Cargo.toml authors: Oscar Beaumont <oscar@otbeaumont.me> |
| `tauri-utils` | 2.9.3 | Apache-2.0 OR MIT | Copyright (c) 2017 - Present Tauri Apps Contributors |
| `tauri-winres` | 0.3.7 | MIT | Copyright (c) 2023 - Present Tauri Apps Contributors<br>Copyright (c) 2016 Max Resch |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | Copyright (c) 2015 Steven Allen |
| `tendril` | 0.5.1 | MIT OR Apache-2.0 | Copyright (c) 2015 Keegan McAllister |
| `termtree` | 0.5.1 | MIT | Copyright (c) Individual contributors |
| `thiserror` | 1.0.69 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `thiserror-impl` | 1.0.69 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `thiserror-impl` | 2.0.21 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `thread_local` | 1.1.10 | MIT OR Apache-2.0 | Copyright (c) 2016 The Rust Project Developers |
| `time` | 0.3.45 | MIT OR Apache-2.0 | Copyright (c) Jacob Pratt et al. |
| `time-core` | 0.1.7 | MIT OR Apache-2.0 | Copyright (c) Jacob Pratt et al. |
| `time-macros` | 0.2.25 | MIT OR Apache-2.0 | Copyright (c) Jacob Pratt et al. |
| `tinystr` | 0.8.5 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `tinyvec` | 1.13.3 | Zlib OR Apache-2.0 OR MIT | Copyright (c) 2019 Daniel "Lokathor" Gee. |
| `tokio` | 1.54.1 | MIT | Copyright (c) Tokio Contributors |
| `tokio-macros` | 2.7.2 | MIT | Copyright (c) 2019 Yoshua Wuyts<br>Copyright (c) Tokio Contributors |
| `tokio-rustls` | 0.26.6 | MIT OR Apache-2.0 | Copyright 2017 quininer kel<br>Copyright (c) 2017 quininer kel |
| `tokio-stream` | 0.1.19 | MIT | Copyright (c) Tokio Contributors |
| `tokio-util` | 0.7.20 | MIT | Copyright (c) Tokio Contributors |
| `toml` | 0.8.2 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml` | 0.9.12+spec-1.1.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml` | 1.2.2+spec-1.1.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml_datetime` | 0.6.3 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `toml_datetime` | 0.7.5+spec-1.1.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml_datetime` | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml_edit` | 0.19.15 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml_edit` | 0.20.2 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml_edit` | 0.25.20+spec-1.1.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml_parser` | 1.1.6+spec-1.1.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `toml_writer` | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | Copyright (c) Individual contributors |
| `tower` | 0.5.3 | MIT | Copyright (c) 2019 Tower Contributors |
| `tower-http` | 0.6.11 | MIT | Copyright (c) 2019-2021 Tower Contributors |
| `tower-layer` | 0.3.3 | MIT | Copyright (c) 2019 Tower Contributors |
| `tower-service` | 0.3.3 | MIT | Copyright (c) 2019 Tower Contributors |
| `tracing` | 0.1.44 | MIT | Copyright (c) 2019 Tokio Contributors |
| `tracing-attributes` | 0.1.31 | MIT | Copyright (c) 2019 Tokio Contributors |
| `tracing-core` | 0.1.36 | MIT | Copyright (c) 2019 Tokio Contributors |
| `tracing-log` | 0.2.0 | MIT | Copyright (c) 2019 Tokio Contributors |
| `tracing-subscriber` | 0.3.23 | MIT | Copyright (c) 2019 Tokio Contributors |
| `tray-icon` | 0.24.2 | MIT OR Apache-2.0 | Copyright (c) 2022-2022 Tauri Programme within The Commons Conservancy<br>PackageCopyrightText: 2020-2022, The Tauri Programme in the Commons Conservancy |
| `try-lock` | 0.2.5 | MIT | Copyright (c) 2018-2023 Sean McArthur<br>Copyright (c) 2016 Alex Crichton |
| `typeid` | 1.0.3 | MIT OR Apache-2.0 | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |
| `typenum` | 1.20.1 | MIT OR Apache-2.0 | Copyright 2014 Paho Lurie-Gregg<br>Copyright (c) 2014 Paho Lurie-Gregg |
| `unarray` | 0.1.4 | MIT OR Apache-2.0 | Copyright (c) [year] [fullname] |
| `unic-char-property` | 0.9.0 | MIT/Apache-2.0 | Cargo.toml authors: The UNIC Project Developers |
| `unic-char-range` | 0.9.0 | MIT/Apache-2.0 | Cargo.toml authors: The UNIC Project Developers |
| `unic-common` | 0.9.0 | MIT/Apache-2.0 | Cargo.toml authors: The UNIC Project Developers |
| `unic-ucd-ident` | 0.9.0 | MIT/Apache-2.0 | Cargo.toml authors: The UNIC Project Developers |
| `unic-ucd-version` | 0.9.0 | MIT/Apache-2.0 | Cargo.toml authors: The UNIC Project Developers |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | Copyright © 1991-2023 Unicode, Inc. |
| `unicode-segmentation` | 1.13.3 | MIT OR Apache-2.0 | Copyright (c) 2015 The Rust Project Developers |
| `universal-hash` | 0.6.1 | MIT OR Apache-2.0 | Copyright (c) 2019-2025 RustCrypto Developers |
| `untrusted` | 0.9.0 | ISC | // Copyright 2015-2016 Brian Smith. |
| `url` | 2.5.9 | MIT OR Apache-2.0 | Copyright (c) 2013-2025 The rust-url developers |
| `urlpattern` | 0.3.0 | MIT | Copyright (c) 2021 the Deno authors |
| `utf_types` | 1.0.0 | Apache-2.0 OR MIT | Cargo.toml authors: Henri Sivonen <hsivonen@hsivonen.fi> |
| `utf8_iter` | 1.1.0 | Apache-2.0 OR MIT | Cargo.toml authors: Henri Sivonen <hsivonen@hsivonen.fi> |
| `utf8parse` | 0.2.2 | Apache-2.0 OR MIT | Copyright (c) 2016 Joe Wilm |
| `uuid` | 1.26.1 | Apache-2.0 OR MIT | Copyright (c) 2014 The Rust Project Developers<br>Copyright (c) 2018 Ashley Mannix, Christopher Armstrong, Dylan DPC, Hunar Roop Kahlon |
| `valuable` | 0.1.1 | MIT | No copyright line in the shipped license files. |
| `vcpkg` | 0.2.15 | MIT/Apache-2.0 | Copyright (c) 2017 Jim McGrath |
| `version_check` | 0.9.5 | MIT/Apache-2.0 | Copyright (c) 2017-2018 Sergio Benitez |
| `version-compare` | 0.2.1 | MIT | Copyright (c) 2017 Tim Visée |
| `vswhom` | 0.1.0 | MIT | Copyright (c) 2019 nabijaczleweli |
| `vswhom-sys` | 0.1.3 | MIT | Copyright (c) 2019 nabijaczleweli |
| `wait-timeout` | 0.2.1 | MIT/Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `walkdir` | 2.5.1 | Unlicense/MIT | Copyright (c) 2015 Andrew Gallant |
| `want` | 0.3.2 | MIT | Copyright (c) 2018-2019 Sean McArthur |
| `wasi` | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Cargo.toml authors: The Cranelift Project Developers |
| `wasip2` | 1.0.1+wasi-0.2.4 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | No copyright line in the shipped license files. |
| `wasm-bindgen` | 0.2.130 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `wasm-bindgen-futures` | 0.4.80 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `wasm-bindgen-macro` | 0.2.130 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `wasm-bindgen-macro-support` | 0.2.130 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `wasm-bindgen-shared` | 0.2.130 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `wasm-streams` | 0.5.0 | MIT OR Apache-2.0 | Cargo.toml authors: Mattias Buelens <mattias@buelens.com> |
| `web_atoms` | 0.2.6 | MIT OR Apache-2.0 | Copyright (c) 2014 The html5ever Project Developers |
| `web-sys` | 0.3.107 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| `web-time` | 1.1.0 | MIT OR Apache-2.0 | Copyright 2023 dAxpeDDa<br>Copyright (c) 2023 dAxpeDDa |
| `webkit2gtk` | 2.0.2 | MIT | Copyright (c) 2016 Boucher, Antoni <bouanto@zoho.com><br>Copyright (c) 2017-2021, The Gtk-rs Project Developers.<br>Copyright (c) 2021, Tauri Programme within The Commons Conservancy |
| `webkit2gtk-sys` | 2.0.2 | MIT | Copyright (c) 2016 Boucher, Antoni <bouanto@zoho.com> |
| `webpki-roots` | 1.0.12 | CDLA-Permissive-2.0 | No copyright line in the shipped license files. |
| `webview2-com` | 0.38.2 | MIT | No copyright line in the shipped license files. |
| `webview2-com-macros` | 0.8.1 | MIT | No copyright line in the shipped license files. |
| `webview2-com-sys` | 0.38.2 | MIT | No copyright line in the shipped license files. |
| `winapi` | 0.3.9 | MIT/Apache-2.0 | Copyright (c) 2015-2018 The winapi-rs Developers |
| `winapi-i686-pc-windows-gnu` | 0.4.0 | MIT/Apache-2.0 | Cargo.toml authors: Peter Atashian <retep998@gmail.com> |
| `winapi-util` | 0.1.11 | Unlicense OR MIT | Copyright (c) 2017 Andrew Gallant |
| `winapi-x86_64-pc-windows-gnu` | 0.4.0 | MIT/Apache-2.0 | Cargo.toml authors: Peter Atashian <retep998@gmail.com> |
| `window-vibrancy` | 0.6.0 | Apache-2.0 OR MIT | Copyright (c) 2020-2022 Tauri Programme within The Commons Conservancy<br>PackageCopyrightText: 2020-2022, The Tauri Programme in the Commons Conservancy |
| `windows` | 0.61.3 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_aarch64_gnullvm` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_aarch64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_aarch64_msvc` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_aarch64_msvc` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_i686_gnu` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_i686_gnu` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_i686_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_i686_msvc` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_i686_msvc` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_x86_64_gnu` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_x86_64_gnu` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_x86_64_gnullvm` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_x86_64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_x86_64_msvc` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows_x86_64_msvc` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-collections` | 0.2.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-core` | 0.61.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-core` | 0.62.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-future` | 0.2.1 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-implement` | 0.60.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-interface` | 0.59.3 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-link` | 0.1.3 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-numerics` | 0.2.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-result` | 0.3.4 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-result` | 0.4.1 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-strings` | 0.4.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-strings` | 0.5.1 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-sys` | 0.45.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-sys` | 0.52.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-sys` | 0.59.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-targets` | 0.42.2 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-targets` | 0.52.6 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-threading` | 0.1.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `windows-version` | 0.1.7 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation.<br>Copyright (c) Microsoft Corporation. |
| `winnow` | 0.5.40 | MIT | No copyright line in the shipped license files. |
| `winnow` | 0.7.15 | MIT | No copyright line in the shipped license files. |
| `winnow` | 1.0.5 | MIT | No copyright line in the shipped license files. |
| `winreg` | 0.56.0 | MIT | Copyright (c) 2015 Igor Shaula |
| `wit-bindgen` | 0.46.0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Cargo.toml authors: Alex Crichton <alex@alexcrichton.com> |
| `writeable` | 0.6.4 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `wry` | 0.55.1 | Apache-2.0 OR MIT | Copyright (c) 2020-2023 Ngo Iok Ui & Tauri Programme within The Commons Conservancy<br>PackageCopyrightText: 2020-2023, The Tauri Programme in the Commons Conservancy |
| `x11` | 2.21.0 | MIT | Cargo.toml authors: daggerbot <daggerbot@gmail.com>, Erle Pereira <erle@erlepereira.com>, AltF02 <contact@altf2.dev> |
| `x11-dl` | 2.21.0 | MIT | Cargo.toml authors: daggerbot <daggerbot@gmail.com>, Erle Pereira <erle@erlepereira.com>, AltF02 <contact@altf2.dev> |
| `yoke` | 0.8.4 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `yoke-derive` | 0.8.4 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `zerocopy` | 0.8.64 | BSD-2-Clause OR Apache-2.0 OR MIT | Copyright 2023 The Fuchsia Authors<br>Copyright 2019 The Fuchsia Authors.<br>Copyright 2023 The Fuchsia Authors |
| `zerocopy-derive` | 0.8.64 | BSD-2-Clause OR Apache-2.0 OR MIT | Copyright 2023 The Fuchsia Authors<br>Copyright 2019 The Fuchsia Authors.<br>Copyright 2023 The Fuchsia Authors |
| `zerofrom` | 0.1.8 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `zerofrom-derive` | 0.1.8 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `zeroize` | 1.9.2 | Apache-2.0 OR MIT | Copyright (c) 2018-2026 The RustCrypto Project Developers |
| `zeroize_derive` | 1.5.0 | Apache-2.0 OR MIT | Copyright (c) 2019-2026 The RustCrypto Project Developers |
| `zerotrie` | 0.2.5 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `zerovec` | 0.11.9 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `zerovec-derive` | 0.11.7 | Unicode-3.0 | Copyright © 2020-2024 Unicode, Inc. |
| `zlib-rs` | 0.6.8 | Zlib | No copyright line in the shipped license files. |
| `zmij` | 1.0.23 | MIT | Cargo.toml authors: David Tolnay <dtolnay@gmail.com> |

## Desktop UI production dependencies (npm)

Each section below is one package that ships in the desktop bundle. The copyright lines and the
license text are read from the installed package; the license files are copied verbatim to
`LICENSES/npm/<package>@<version>/`.

### `@fontsource/ibm-plex-mono` 5.3.0 — OFL-1.1

Copyright notice(s) from the shipped package:

- Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-ThinItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-ExtraLight.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-ExtraLightItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Light.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-LightItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Regular.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Italic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Medium.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-MediumItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-SemiBold.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-SemiBoldItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Bold.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-BoldItalic.ttf: Copyright 2017 IBM Corp. All rights reserved.

**LICENSE** ([verbatim file](LICENSES/npm/@fontsource/ibm-plex-mono@5.3.0/LICENSE))

````text
Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-ThinItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-ExtraLight.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-ExtraLightItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Light.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-LightItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Regular.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Italic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Medium.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-MediumItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-SemiBold.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-SemiBoldItalic.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-Bold.ttf: Copyright 2017 IBM Corp. All rights reserved. IBMPlexMono-BoldItalic.ttf: Copyright 2017 IBM Corp. All rights reserved.

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL


-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
````

### `@fontsource/ibm-plex-sans` 5.3.0 — OFL-1.1

Copyright notice(s) from the shipped package:

- Copyright 2019 IBM Corp. All rights reserved. IBMPlexSans-Italic[wdth,wght].ttf: Copyright 2019 IBM Corp. All rights reserved.

**LICENSE** ([verbatim file](LICENSES/npm/@fontsource/ibm-plex-sans@5.3.0/LICENSE))

````text
Copyright 2019 IBM Corp. All rights reserved. IBMPlexSans-Italic[wdth,wght].ttf: Copyright 2019 IBM Corp. All rights reserved.

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL


-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
````

### `@mapbox/jsonlint-lines-primitives` 2.0.3 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2012 Zachary Carter

**LICENSE** ([verbatim file](LICENSES/npm/@mapbox/jsonlint-lines-primitives@2.0.3/LICENSE))

````text
MIT License

Copyright (c) 2012 Zachary Carter

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@mapbox/point-geometry` 1.1.0 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2024, Mapbox

**LICENSE** ([verbatim file](LICENSES/npm/@mapbox/point-geometry@1.1.0/LICENSE))

````text
Copyright (c) 2024, Mapbox

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
````

### `@mapbox/tiny-sdf` 2.3.0 — BSD-2-Clause

Copyright notice(s) from the shipped package:

- Copyright (c) 2016-2024 Mapbox, Inc.

**LICENSE.txt** ([verbatim file](LICENSES/npm/@mapbox/tiny-sdf@2.3.0/LICENSE.txt))

````text
BSD-2-Clause
Copyright (c) 2016-2024 Mapbox, Inc.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS “AS IS” AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
````

### `@mapbox/unitbezier` 1.0.0 — BSD-2-Clause

Copyright notice(s) from the shipped package:

- Copyright (C) 2008 Apple Inc. All Rights Reserved.

**LICENSE** ([verbatim file](LICENSES/npm/@mapbox/unitbezier@1.0.0/LICENSE))

````text
BSD-2-Clause

Copyright (C) 2008 Apple Inc. All Rights Reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

Ported from Webkit
http://svn.webkit.org/repository/webkit/trunk/Source/WebCore/platform/graphics/UnitBezier.h
````

### `@mapbox/vector-tile` 3.0.0 — BSD-3-Clause

Copyright notice(s) from the shipped package:

- Copyright (c) 2024, Mapbox

**LICENSE.txt** ([verbatim file](LICENSES/npm/@mapbox/vector-tile@3.0.0/LICENSE.txt))

````text
Copyright (c) 2024, Mapbox

All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

    * Redistributions of source code must retain the above copyright notice,
      this list of conditions and the following disclaimer.
    * Redistributions in binary form must reproduce the above copyright notice,
      this list of conditions and the following disclaimer in the documentation
      and/or other materials provided with the distribution.
    * Neither the name of Mapbox nor the names of its contributors
      may be used to endorse or promote products derived from this software
      without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
````

### `@maplibre/geojson-vt` 6.3.3 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2025 MapLibre contributors
- Copyright (c) 2024, Mapbox

**LICENSE** ([verbatim file](LICENSES/npm/@maplibre/geojson-vt@6.3.3/LICENSE))

````text
The MIT License (MIT)

Copyright (c) 2025 MapLibre contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

--------------------------------------------------------------------------------

ISC License

Copyright (c) 2024, Mapbox

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
````

### `@maplibre/maplibre-gl-style-spec` 26.9.0 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2020, MapLibre contributors
- Copyright (c) 2020, Mapbox
- Copyright (C) 2011 by Evan Wallace
- Copyright 2010-2016 Mike Bostock

**LICENSE.txt** ([verbatim file](LICENSES/npm/@maplibre/maplibre-gl-style-spec@26.9.0/LICENSE.txt))

````text
Copyright (c) 2020, MapLibre contributors

All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

    * Redistributions of source code must retain the above copyright notice,
      this list of conditions and the following disclaimer.
    * Redistributions in binary form must reproduce the above copyright notice,
      this list of conditions and the following disclaimer in the documentation
      and/or other materials provided with the distribution.
    * Neither the name of MapLibre GL JS nor the names of its contributors
      may be used to endorse or promote products derived from this software
      without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.


-------------------------------------------------------------------------------

Contains code from mapbox-gl-js v1.13 and earlier

Version v1.13 of mapbox-gl-js and earlier are licensed under a BSD-3-Clause license

Copyright (c) 2020, Mapbox
Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice,
  this list of conditions and the following disclaimer.
* Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.
* Neither the name of Mapbox GL JS nor the names of its contributors
  may be used to endorse or promote products derived from this software
  without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE,
EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.


-------------------------------------------------------------------------------

Contains code from glfx.js

Copyright (C) 2011 by Evan Wallace

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.

--------------------------------------------------------------------------------

Contains a portion of d3-color https://github.com/d3/d3-color

Copyright 2010-2016 Mike Bostock
All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice, this
  list of conditions and the following disclaimer.

* Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.

* Neither the name of the author nor the names of contributors may be used to
  endorse or promote products derived from this software without specific prior
  written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
````

### `@maplibre/mlt` 1.3.0 — (MIT OR Apache-2.0)

Copyright notice(s) from the shipped package:

- Copyright (c) 2024 MapLibre contributors
- Copyright 2024 MapLibre contributors

**LICENSE.txt** ([verbatim file](LICENSES/npm/@maplibre/mlt@1.3.0/LICENSE.txt))

````text
===== MIT License =====
MIT License

Copyright (c) 2024 MapLibre contributors

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.

===== Apache License 2.0 =====
                              Apache License
                        Version 2.0, January 2004
                     http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

1. Definitions.

   "License" shall mean the terms and conditions for use, reproduction,
   and distribution as defined by Sections 1 through 9 of this document.

   "Licensor" shall mean the copyright owner or entity authorized by
   the copyright owner that is granting the License.

   "Legal Entity" shall mean the union of the acting entity and all
   other entities that control, are controlled by, or are under common
   control with that entity. For the purposes of this definition,
   "control" means (i) the power, direct or indirect, to cause the
   direction or management of such entity, whether by contract or
   otherwise, or (ii) ownership of fifty percent (50%) or more of the
   outstanding shares, or (iii) beneficial ownership of such entity.

   "You" (or "Your") shall mean an individual or Legal Entity
   exercising permissions granted by this License.

   "Source" form shall mean the preferred form for making modifications,
   including but not limited to software source code, documentation
   source, and configuration files.

   "Object" form shall mean any form resulting from mechanical
   transformation or translation of a Source form, including but
   not limited to compiled object code, generated documentation,
   and conversions to other media types.

   "Work" shall mean the work of authorship, whether in Source or
   Object form, made available under the License, as indicated by a
   copyright notice that is included in or attached to the work
   (an example is provided in the Appendix below).

   "Derivative Works" shall mean any work, whether in Source or Object
   form, that is based on (or derived from) the Work and for which the
   editorial revisions, annotations, elaborations, or other modifications
   represent, as a whole, an original work of authorship. For the purposes
   of this License, Derivative Works shall not include works that remain
   separable from, or merely link (or bind by name) to the interfaces of,
   the Work and Derivative Works thereof.

   "Contribution" shall mean any work of authorship, including
   the original version of the Work and any modifications or additions
   to that Work or Derivative Works thereof, that is intentionally
   submitted to Licensor for inclusion in the Work by the copyright owner
   or by an individual or Legal Entity authorized to submit on behalf of
   the copyright owner. For the purposes of this definition, "submitted"
   means any form of electronic, verbal, or written communication sent
   to the Licensor or its representatives, including but not limited to
   communication on electronic mailing lists, source code control systems,
   and issue tracking systems that are managed by, or on behalf of, the
   Licensor for the purpose of discussing and improving the Work, but
   excluding communication that is conspicuously marked or otherwise
   designated in writing by the copyright owner as "Not a Contribution."

   "Contributor" shall mean Licensor and any individual or Legal Entity
   on behalf of whom a Contribution has been received by Licensor and
   subsequently incorporated within the Work.

2. Grant of Copyright License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   copyright license to reproduce, prepare Derivative Works of,
   publicly display, publicly perform, sublicense, and distribute the
   Work and such Derivative Works in Source or Object form.

3. Grant of Patent License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   (except as stated in this section) patent license to make, have made,
   use, offer to sell, sell, import, and otherwise transfer the Work,
   where such license applies only to those patent claims licensable
   by such Contributor that are necessarily infringed by their
   Contribution(s) alone or by combination of their Contribution(s)
   with the Work to which such Contribution(s) was submitted. If You
   institute patent litigation against any entity (including a
   cross-claim or counterclaim in a lawsuit) alleging that the Work
   or a Contribution incorporated within the Work constitutes direct
   or contributory patent infringement, then any patent licenses
   granted to You under this License for that Work shall terminate
   as of the date such litigation is filed.

4. Redistribution. You may reproduce and distribute copies of the
   Work or Derivative Works thereof in any medium, with or without
   modifications, and in Source or Object form, provided that You
   meet the following conditions:

   (a) You must give any other recipients of the Work or
       Derivative Works a copy of this License; and

   (b) You must cause any modified files to carry prominent notices
       stating that You changed the files; and

   (c) You must retain, in the Source form of any Derivative Works
       that You distribute, all copyright, patent, trademark, and
       attribution notices from the Source form of the Work,
       excluding those notices that do not pertain to any part of
       the Derivative Works; and

   (d) If the Work includes a "NOTICE" text file as part of its
       distribution, then any Derivative Works that You distribute must
       include a readable copy of the attribution notices contained
       within such NOTICE file, excluding those notices that do not
       pertain to any part of the Derivative Works, in at least one
       of the following places: within a NOTICE text file distributed
       as part of the Derivative Works; within the Source form or
       documentation, if provided along with the Derivative Works; or,
       within a display generated by the Derivative Works, if and
       wherever such third-party notices normally appear. The contents
       of the NOTICE file are for informational purposes only and
       do not modify the License. You may add Your own attribution
       notices within Derivative Works that You distribute, alongside
       or as an addendum to the NOTICE text from the Work, provided
       that such additional attribution notices cannot be construed
       as modifying the License.

   You may add Your own copyright statement to Your modifications and
   may provide additional or different license terms and conditions
   for use, reproduction, or distribution of Your modifications, or
   for any such Derivative Works as a whole, provided Your use,
   reproduction, and distribution of the Work otherwise complies with
   the conditions stated in this License.

5. Submission of Contributions. Unless You explicitly state otherwise,
   any Contribution intentionally submitted for inclusion in the Work
   by You to the Licensor shall be under the terms and conditions of
   this License, without any additional terms or conditions.
   Notwithstanding the above, nothing herein shall supersede or modify
   the terms of any separate license agreement you may have executed
   with Licensor regarding such Contributions.

6. Trademarks. This License does not grant permission to use the trade
   names, trademarks, service marks, or product names of the Licensor,
   except as required for reasonable and customary use in describing the
   origin of the Work and reproducing the content of the NOTICE file.

7. Disclaimer of Warranty. Unless required by applicable law or
   agreed to in writing, Licensor provides the Work (and each
   Contributor provides its Contributions) on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
   implied, including, without limitation, any warranties or conditions
   of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
   PARTICULAR PURPOSE. You are solely responsible for determining the
   appropriateness of using or redistributing the Work and assume any
   risks associated with Your exercise of permissions under this License.

8. Limitation of Liability. In no event and under no legal theory,
   whether in tort (including negligence), contract, or otherwise,
   unless required by applicable law (such as deliberate and grossly
   negligent acts) or agreed to in writing, shall any Contributor be
   liable to You for damages, including any direct, indirect, special,
   incidental, or consequential damages of any character arising as a
   result of this License or out of the use or inability to use the
   Work (including but not limited to damages for loss of goodwill,
   work stoppage, computer failure or malfunction, or any and all
   other commercial damages or losses), even if such Contributor
   has been advised of the possibility of such damages.

9. Accepting Warranty or Additional Liability. While redistributing
   the Work or Derivative Works thereof, You may choose to offer,
   and charge a fee for, acceptance of support, warranty, indemnity,
   or other liability obligations and/or rights consistent with this
   License. However, in accepting such obligations, You may act only
   on Your own behalf and on Your sole responsibility, not on behalf
   of any other Contributor, and only if You agree to indemnify,
   defend, and hold each Contributor harmless for any liability
   incurred by, or claims asserted against, such Contributor by reason
   of your accepting any such warranty or additional liability.

END OF TERMS AND CONDITIONS

APPENDIX: How to apply the Apache License to your work.

   To apply the Apache License to your work, attach the following
   boilerplate notice, with the fields enclosed by brackets "[]"
   replaced with your own identifying information. (Don't include
   the brackets!)  The text should be enclosed in the appropriate
   comment syntax for the file format. We also recommend that a
   file or class name and description of purpose be included on the
   same "printed page" as the copyright notice for easier
   identification within third-party archives.

Copyright 2024 MapLibre contributors

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
````

### `@maplibre/vt-pbf` 4.3.3 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2025 MapLibre contributors
- Copyright (c) 2015 Anand Thakker
- Copyright (c) 2014, Mapbox

**LICENSE** ([verbatim file](LICENSES/npm/@maplibre/vt-pbf@4.3.3/LICENSE))

````text
The MIT License (MIT)

Copyright (c) 2025 MapLibre contributors

Copyright (c) 2015 Anand Thakker

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

--------------------------------------------------------------------------------

Contains geojson_wrapper.js from https://github.com/mapbox/mapbox-gl-js

Copyright (c) 2014, Mapbox

All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

    * Redistributions of source code must retain the above copyright notice,
      this list of conditions and the following disclaimer.
    * Redistributions in binary form must reproduce the above copyright notice,
      this list of conditions and the following disclaimer in the documentation
      and/or other materials provided with the distribution.
    * Neither the name of Mapbox GL JS nor the names of its contributors
      may be used to endorse or promote products derived from this software
      without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

````

### `@radix-ui/primitive` 1.2.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/primitive@1.2.0/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-compose-refs` 1.1.5 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-compose-refs@1.1.5/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-context` 1.3.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-context@1.3.0/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-dialog` 1.3.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-dialog@1.3.1/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-dismissable-layer` 1.2.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-dismissable-layer@1.2.1/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-focus-guards` 1.2.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-focus-guards@1.2.0/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-focus-scope` 1.3.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-focus-scope@1.3.1/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-id` 1.1.4 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-id@1.1.4/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-portal` 1.2.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-portal@1.2.0/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-presence` 1.1.11 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-presence@1.1.11/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-primitive` 2.2.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-primitive@2.2.0/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-slot` 1.5.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-slot@1.5.0/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-use-callback-ref` 1.1.5 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-use-callback-ref@1.1.5/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-use-controllable-state` 1.3.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-use-controllable-state@1.3.0/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-use-effect-event` 0.0.5 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-use-effect-event@0.0.5/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@radix-ui/react-use-layout-effect` 1.1.4 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 WorkOS

**LICENSE** ([verbatim file](LICENSES/npm/@radix-ui/react-use-layout-effect@1.1.4/LICENSE))

````text
MIT License

Copyright (c) 2022 WorkOS

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@tanstack/query-core` 5.108.2 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2021-present Tanner Linsley

**LICENSE** ([verbatim file](LICENSES/npm/@tanstack/query-core@5.108.2/LICENSE))

````text
MIT License

Copyright (c) 2021-present Tanner Linsley

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@tanstack/react-query` 5.108.2 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2021-present Tanner Linsley

**LICENSE** ([verbatim file](LICENSES/npm/@tanstack/react-query@5.108.2/LICENSE))

````text
MIT License

Copyright (c) 2021-present Tanner Linsley

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@tauri-apps/api` 2.12.5 — Apache-2.0 OR MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2017 - Present Tauri Apps Contributors

**LICENSE-APACHE-2.0** ([verbatim file](LICENSES/npm/@tauri-apps/api@2.12.5/LICENSE-APACHE-2.0))

````text

                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

   TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

   1. Definitions.

      "License" shall mean the terms and conditions for use, reproduction,
      and distribution as defined by Sections 1 through 9 of this document.

      "Licensor" shall mean the copyright owner or entity authorized by
      the copyright owner that is granting the License.

      "Legal Entity" shall mean the union of the acting entity and all
      other entities that control, are controlled by, or are under common
      control with that entity. For the purposes of this definition,
      "control" means (i) the power, direct or indirect, to cause the
      direction or management of such entity, whether by contract or
      otherwise, or (ii) ownership of fifty percent (50%) or more of the
      outstanding shares, or (iii) beneficial ownership of such entity.

      "You" (or "Your") shall mean an individual or Legal Entity
      exercising permissions granted by this License.

      "Source" form shall mean the preferred form for making modifications,
      including but not limited to software source code, documentation
      source, and configuration files.

      "Object" form shall mean any form resulting from mechanical
      transformation or translation of a Source form, including but
      not limited to compiled object code, generated documentation,
      and conversions to other media types.

      "Work" shall mean the work of authorship, whether in Source or
      Object form, made available under the License, as indicated by a
      copyright notice that is included in or attached to the work
      (an example is provided in the Appendix below).

      "Derivative Works" shall mean any work, whether in Source or Object
      form, that is based on (or derived from) the Work and for which the
      editorial revisions, annotations, elaborations, or other modifications
      represent, as a whole, an original work of authorship. For the purposes
      of this License, Derivative Works shall not include works that remain
      separable from, or merely link (or bind by name) to the interfaces of,
      the Work and Derivative Works thereof.

      "Contribution" shall mean any work of authorship, including
      the original version of the Work and any modifications or additions
      to that Work or Derivative Works thereof, that is intentionally
      submitted to Licensor for inclusion in the Work by the copyright owner
      or by an individual or Legal Entity authorized to submit on behalf of
      the copyright owner. For the purposes of this definition, "submitted"
      means any form of electronic, verbal, or written communication sent
      to the Licensor or its representatives, including but not limited to
      communication on electronic mailing lists, source code control systems,
      and issue tracking systems that are managed by, or on behalf of, the
      Licensor for the purpose of discussing and improving the Work, but
      excluding communication that is conspicuously marked or otherwise
      designated in writing by the copyright owner as "Not a Contribution."

      "Contributor" shall mean Licensor and any individual or Legal Entity
      on behalf of whom a Contribution has been received by Licensor and
      subsequently incorporated within the Work.

   2. Grant of Copyright License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      copyright license to reproduce, prepare Derivative Works of,
      publicly display, publicly perform, sublicense, and distribute the
      Work and such Derivative Works in Source or Object form.

   3. Grant of Patent License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      (except as stated in this section) patent license to make, have made,
      use, offer to sell, sell, import, and otherwise transfer the Work,
      where such license applies only to those patent claims licensable
      by such Contributor that are necessarily infringed by their
      Contribution(s) alone or by combination of their Contribution(s)
      with the Work to which such Contribution(s) was submitted. If You
      institute patent litigation against any entity (including a
      cross-claim or counterclaim in a lawsuit) alleging that the Work
      or a Contribution incorporated within the Work constitutes direct
      or contributory patent infringement, then any patent licenses
      granted to You under this License for that Work shall terminate
      as of the date such litigation is filed.

   4. Redistribution. You may reproduce and distribute copies of the
      Work or Derivative Works thereof in any medium, with or without
      modifications, and in Source or Object form, provided that You
      meet the following conditions:

      (a) You must give any other recipients of the Work or
          Derivative Works a copy of this License; and

      (b) You must cause any modified files to carry prominent notices
          stating that You changed the files; and

      (c) You must retain, in the Source form of any Derivative Works
          that You distribute, all copyright, patent, trademark, and
          attribution notices from the Source form of the Work,
          excluding those notices that do not pertain to any part of
          the Derivative Works; and

      (d) If the Work includes a "NOTICE" text file as part of its
          distribution, then any Derivative Works that You distribute must
          include a readable copy of the attribution notices contained
          within such NOTICE file, excluding those notices that do not
          pertain to any part of the Derivative Works, in at least one
          of the following places: within a NOTICE text file distributed
          as part of the Derivative Works; within the Source form or
          documentation, if provided along with the Derivative Works; or,
          within a display generated by the Derivative Works, if and
          wherever such third-party notices normally appear. The contents
          of the NOTICE file are for informational purposes only and
          do not modify the License. You may add Your own attribution
          notices within Derivative Works that You distribute, alongside
          or as an addendum to the NOTICE text from the Work, provided
          that such additional attribution notices cannot be construed
          as modifying the License.

      You may add Your own copyright statement to Your modifications and
      may provide additional or different license terms and conditions
      for use, reproduction, or distribution of Your modifications, or
      for any such Derivative Works as a whole, provided Your use,
      reproduction, and distribution of the Work otherwise complies with
      the conditions stated in this License.

   5. Submission of Contributions. Unless You explicitly state otherwise,
      any Contribution intentionally submitted for inclusion in the Work
      by You to the Licensor shall be under the terms and conditions of
      this License, without any additional terms or conditions.
      Notwithstanding the above, nothing herein shall supersede or modify
      the terms of any separate license agreement you may have executed
      with Licensor regarding such Contributions.

   6. Trademarks. This License does not grant permission to use the trade
      names, trademarks, service marks, or product names of the Licensor,
      except as required for reasonable and customary use in describing the
      origin of the Work and reproducing the content of the NOTICE file.

   7. Disclaimer of Warranty. Unless required by applicable law or
      agreed to in writing, Licensor provides the Work (and each
      Contributor provides its Contributions) on an "AS IS" BASIS,
      WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
      implied, including, without limitation, any warranties or conditions
      of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
      PARTICULAR PURPOSE. You are solely responsible for determining the
      appropriateness of using or redistributing the Work and assume any
      risks associated with Your exercise of permissions under this License.

   8. Limitation of Liability. In no event and under no legal theory,
      whether in tort (including negligence), contract, or otherwise,
      unless required by applicable law (such as deliberate and grossly
      negligent acts) or agreed to in writing, shall any Contributor be
      liable to You for damages, including any direct, indirect, special,
      incidental, or consequential damages of any character arising as a
      result of this License or out of the use or inability to use the
      Work (including but not limited to damages for loss of goodwill,
      work stoppage, computer failure or malfunction, or any and all
      other commercial damages or losses), even if such Contributor
      has been advised of the possibility of such damages.

   9. Accepting Warranty or Additional Liability. While redistributing
      the Work or Derivative Works thereof, You may choose to offer,
      and charge a fee for, acceptance of support, warranty, indemnity,
      or other liability obligations and/or rights consistent with this
      License. However, in accepting such obligations, You may act only
      on Your own behalf and on Your sole responsibility, not on behalf
      of any other Contributor, and only if You agree to indemnify,
      defend, and hold each Contributor harmless for any liability
      incurred by, or claims asserted against, such Contributor by reason
      of your accepting any such warranty or additional liability.

   END OF TERMS AND CONDITIONS
````

**LICENSE-MIT** ([verbatim file](LICENSES/npm/@tauri-apps/api@2.12.5/LICENSE-MIT))

````text
MIT License

Copyright (c) 2017 - Present Tauri Apps Contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `@types/geojson` 7946.0.16 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) Microsoft Corporation.

**LICENSE** ([verbatim file](LICENSES/npm/@types/geojson@7946.0.16/LICENSE))

````text
    MIT License

    Copyright (c) Microsoft Corporation.

    Permission is hereby granted, free of charge, to any person obtaining a copy
    of this software and associated documentation files (the "Software"), to deal
    in the Software without restriction, including without limitation the rights
    to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
    copies of the Software, and to permit persons to whom the Software is
    furnished to do so, subject to the following conditions:

    The above copyright notice and this permission notice shall be included in all
    copies or substantial portions of the Software.

    THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
    IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
    FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
    AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
    LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
    OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
    SOFTWARE
````

### `aria-hidden` 1.2.6 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2017 Anton Korzunov

**LICENSE** ([verbatim file](LICENSES/npm/aria-hidden@1.2.6/LICENSE))

````text
MIT License

Copyright (c) 2017 Anton Korzunov

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `bidi-js` 1.1.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2021 Jason Johnston

**LICENSE.txt** ([verbatim file](LICENSES/npm/bidi-js@1.1.0/LICENSE.txt))

````text
Copyright (c) 2021 Jason Johnston

MIT License

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
````

### `cookie` 1.1.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2012-2014 Roman Shtylman <shtylman@gmail.com>
- Copyright (c) 2015 Douglas Christopher Wilson <doug@somethingdoug.com>

**LICENSE** ([verbatim file](LICENSES/npm/cookie@1.1.1/LICENSE))

````text
(The MIT License)

Copyright (c) 2012-2014 Roman Shtylman <shtylman@gmail.com>
Copyright (c) 2015 Douglas Christopher Wilson <doug@somethingdoug.com>

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
'Software'), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED 'AS IS', WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

````

### `detect-node-es` 1.1.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2017 Ilya Kantor

**LICENSE** ([verbatim file](LICENSES/npm/detect-node-es@1.1.0/LICENSE))

````text
MIT License

Copyright (c) 2017 Ilya Kantor

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `earcut` 3.2.4 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2026, Mapbox

**LICENSE** ([verbatim file](LICENSES/npm/earcut@3.2.4/LICENSE))

````text
ISC License

Copyright (c) 2026, Mapbox

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
````

### `get-nonce` 1.0.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2020 Anton Korzunov

**LICENSE** ([verbatim file](LICENSES/npm/get-nonce@1.0.1/LICENSE))

````text
MIT License

Copyright (c) 2020 Anton Korzunov

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `gl-matrix` 3.4.4 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2015-2025, Brandon Jones, Colin MacKenzie IV.

**LICENSE.md** ([verbatim file](LICENSES/npm/gl-matrix@3.4.4/LICENSE.md))

````text
Copyright (c) 2015-2025, Brandon Jones, Colin MacKenzie IV.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
````

### `json-stringify-pretty-compact` 4.0.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2014, 2016, 2017, 2019, 2021, 2022 Simon Lydell

**LICENSE** ([verbatim file](LICENSES/npm/json-stringify-pretty-compact@4.0.0/LICENSE))

````text
The MIT License (MIT)

Copyright (c) 2014, 2016, 2017, 2019, 2021, 2022 Simon Lydell

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
````

### `kdbush` 4.1.0 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2026, Vladimir Agafonkin

**LICENSE** ([verbatim file](LICENSES/npm/kdbush@4.1.0/LICENSE))

````text
ISC License

Copyright (c) 2026, Vladimir Agafonkin

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
````

### `maplibre-gl` 6.19.0 — BSD-3-Clause

Copyright notice(s) from the shipped package:

- Copyright (c) 2023, MapLibre contributors
- Copyright (c) 2020, Mapbox
- Copyright (C) 2011 by Evan Wallace
- Copyright 2010-2016 Mike Bostock

**LICENSE.txt** ([verbatim file](LICENSES/npm/maplibre-gl@6.19.0/LICENSE.txt))

````text
Copyright (c) 2023, MapLibre contributors

All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

    * Redistributions of source code must retain the above copyright notice,
      this list of conditions and the following disclaimer.
    * Redistributions in binary form must reproduce the above copyright notice,
      this list of conditions and the following disclaimer in the documentation
      and/or other materials provided with the distribution.
    * Neither the name of MapLibre GL JS nor the names of its contributors
      may be used to endorse or promote products derived from this software
      without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.


-------------------------------------------------------------------------------

Contains code from mapbox-gl-js v1.13 and earlier

Version v1.13 of mapbox-gl-js and earlier are licensed under a BSD-3-Clause license

Copyright (c) 2020, Mapbox
Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice,
  this list of conditions and the following disclaimer.
* Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.
* Neither the name of Mapbox GL JS nor the names of its contributors
  may be used to endorse or promote products derived from this software
  without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE,
EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.


-------------------------------------------------------------------------------

Contains code from glfx.js

Copyright (C) 2011 by Evan Wallace

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.

--------------------------------------------------------------------------------

Contains a portion of d3-color https://github.com/d3/d3-color

Copyright 2010-2016 Mike Bostock
All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice, this
  list of conditions and the following disclaimer.

* Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.

* Neither the name of the author nor the names of contributors may be used to
  endorse or promote products derived from this software without specific prior
  written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
````

### `minimist` 1.2.8 — MIT

Copyright notice(s) from the shipped package:

No copyright line is shipped in the package files. package.json author: James Halliday <mail@substack.net>.

**LICENSE** ([verbatim file](LICENSES/npm/minimist@1.2.8/LICENSE))

````text
This software is released under the MIT license:

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
````

### `murmurhash-js` 1.0.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2011 Gary Court

**PACKAGE-NOTICE.txt** ([verbatim file](LICENSES/npm/murmurhash-js@1.0.0/PACKAGE-NOTICE.txt))

````text
Package: murmurhash-js@1.0.0
license (package.json): MIT
author (package.json): Gary Court

This package does not ship a LICENSE file. The license terms declared by the package
are the MIT terms reproduced in LICENSES/.

Copyright notice(s) found in the package files:

- Copyright (c) 2011 Gary Court
````

### `pbf` 5.2.0 — BSD-3-Clause

Copyright notice(s) from the shipped package:

- Copyright (c) 2026, Mapbox

**LICENSE** ([verbatim file](LICENSES/npm/pbf@5.2.0/LICENSE))

````text
Copyright (c) 2026, Mapbox
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice, this
  list of conditions and the following disclaimer.

* Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.

* Neither the name of pbf nor the names of its
  contributors may be used to endorse or promote products derived from
  this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
````

### `potpack` 2.1.0 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2025, Mapbox

**LICENSE** ([verbatim file](LICENSES/npm/potpack@2.1.0/LICENSE))

````text
ISC License

Copyright (c) 2025, Mapbox

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
````

### `protocol-buffers-schema` 3.6.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2014 Mathias Buus

**LICENSE** ([verbatim file](LICENSES/npm/protocol-buffers-schema@3.6.1/LICENSE))

````text
The MIT License (MIT)

Copyright (c) 2014 Mathias Buus

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
````

### `quickselect` 3.0.0 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2024, Vladimir Agafonkin

**LICENSE** ([verbatim file](LICENSES/npm/quickselect@3.0.0/LICENSE))

````text
ISC License

Copyright (c) 2024, Vladimir Agafonkin

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
````

### `react` 19.3.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) Meta Platforms, Inc. and affiliates.

**LICENSE** ([verbatim file](LICENSES/npm/react@19.3.1/LICENSE))

````text
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `react-dom` 19.3.1 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) Meta Platforms, Inc. and affiliates.

**LICENSE** ([verbatim file](LICENSES/npm/react-dom@19.3.1/LICENSE))

````text
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `react-remove-scroll` 2.7.2 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2017 Anton Korzunov

**LICENSE** ([verbatim file](LICENSES/npm/react-remove-scroll@2.7.2/LICENSE))

````text
MIT License

Copyright (c) 2017 Anton Korzunov

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `react-remove-scroll-bar` 2.3.8 — MIT

Copyright notice(s) from the shipped package:

No copyright line is shipped in the package files. package.json author: Anton Korzunov <thekashey@gmail.com>.

**PACKAGE-NOTICE.txt** ([verbatim file](LICENSES/npm/react-remove-scroll-bar@2.3.8/PACKAGE-NOTICE.txt))

````text
Package: react-remove-scroll-bar@2.3.8
license (package.json): MIT
author (package.json): Anton Korzunov <thekashey@gmail.com>

This package does not ship a LICENSE file. The license terms declared by the package
are the MIT terms reproduced in LICENSES/.
````

### `react-router` 7.18.6 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) React Training LLC 2015-2019
- Copyright (c) Remix Software Inc. 2020-2021
- Copyright (c) Shopify Inc. 2022-2023

**LICENSE.md** ([verbatim file](LICENSES/npm/react-router@7.18.6/LICENSE.md))

````text
MIT License

Copyright (c) React Training LLC 2015-2019
Copyright (c) Remix Software Inc. 2020-2021
Copyright (c) Shopify Inc. 2022-2023

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `react-router-dom` 7.18.6 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) React Training LLC 2015-2019
- Copyright (c) Remix Software Inc. 2020-2021
- Copyright (c) Shopify Inc. 2022-2023

**LICENSE.md** ([verbatim file](LICENSES/npm/react-router-dom@7.18.6/LICENSE.md))

````text
MIT License

Copyright (c) React Training LLC 2015-2019
Copyright (c) Remix Software Inc. 2020-2021
Copyright (c) Shopify Inc. 2022-2023

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `react-style-singleton` 2.2.3 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2017 Anton Korzunov

**LICENSE** ([verbatim file](LICENSES/npm/react-style-singleton@2.2.3/LICENSE))

````text
MIT License

Copyright (c) 2017 Anton Korzunov

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `require-from-string` 2.0.2 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) Vsevolod Strukchinsky <floatdrop@gmail.com> (github.com/floatdrop)

**license** ([verbatim file](LICENSES/npm/require-from-string@2.0.2/license))

````text
The MIT License (MIT)

Copyright (c) Vsevolod Strukchinsky <floatdrop@gmail.com> (github.com/floatdrop)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
````

### `scheduler` 0.28.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) Meta Platforms, Inc. and affiliates.

**LICENSE** ([verbatim file](LICENSES/npm/scheduler@0.28.0/LICENSE))

````text
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `set-cookie-parser` 2.7.3 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2015 Nathan Friedly <nathan@nfriedly.com> (http://nfriedly.com/)

**LICENSE** ([verbatim file](LICENSES/npm/set-cookie-parser@2.7.3/LICENSE))

````text
The MIT License (MIT)

Copyright (c) 2015 Nathan Friedly <nathan@nfriedly.com> (http://nfriedly.com/)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
````

### `tinyqueue` 3.0.0 — ISC

Copyright notice(s) from the shipped package:

- Copyright (c) 2017, Vladimir Agafonkin

**LICENSE** ([verbatim file](LICENSES/npm/tinyqueue@3.0.0/LICENSE))

````text
ISC License

Copyright (c) 2017, Vladimir Agafonkin

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
````

### `tslib` 2.9.1 — 0BSD

Copyright notice(s) from the shipped package:

- Copyright (c) Microsoft Corporation.

**LICENSE.txt** ([verbatim file](LICENSES/npm/tslib@2.9.1/LICENSE.txt))

````text
Copyright (c) Microsoft Corporation.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
````

### `uplot` 1.6.32 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2022 Leon Sorokin

**LICENSE** ([verbatim file](LICENSES/npm/uplot@1.6.32/LICENSE))

````text
The MIT License (MIT)

Copyright (c) 2022 Leon Sorokin

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
````

### `use-callback-ref` 1.3.3 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2017 Anton Korzunov

**LICENSE** ([verbatim file](LICENSES/npm/use-callback-ref@1.3.3/LICENSE))

````text
MIT License

Copyright (c) 2017 Anton Korzunov

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `use-sidecar` 1.1.3 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2017 Anton Korzunov

**LICENSE** ([verbatim file](LICENSES/npm/use-sidecar@1.1.3/LICENSE))

````text
MIT License

Copyright (c) 2017 Anton Korzunov

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````

### `zustand` 5.1.0 — MIT

Copyright notice(s) from the shipped package:

- Copyright (c) 2019 Paul Henschel

**LICENSE** ([verbatim file](LICENSES/npm/zustand@5.1.0/LICENSE))

````text
MIT License

Copyright (c) 2019 Paul Henschel

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
````


## License texts

The Rust dependency table above uses these family texts. Shipped npm packages additionally have
their own verbatim files under `LICENSES/npm/`.

| SPDX identifier | Text |
|---|---|
| AGPL-3.0-or-later | [`LICENSES/AGPL-3.0-or-later.txt`](LICENSES/AGPL-3.0-or-later.txt) |
| Apache-2.0 | [`LICENSES/Apache-2.0.txt`](LICENSES/Apache-2.0.txt) |
| Apache-2.0 WITH LLVM-exception | [`LICENSES/Apache-2.0-LLVM-exception.txt`](LICENSES/Apache-2.0-LLVM-exception.txt) |
| BSD-2-Clause | [`LICENSES/BSD-2-Clause.txt`](LICENSES/BSD-2-Clause.txt) |
| BSD-3-Clause | [`LICENSES/BSD-3-Clause.txt`](LICENSES/BSD-3-Clause.txt) |
| BSL-1.0 | [`LICENSES/BSL-1.0.txt`](LICENSES/BSL-1.0.txt) |
| CC0-1.0 | [`LICENSES/CC0-1.0.txt`](LICENSES/CC0-1.0.txt) |
| CDLA-Permissive-2.0 | [`LICENSES/CDLA-Permissive-2.0.txt`](LICENSES/CDLA-Permissive-2.0.txt) |
| ISC | [`LICENSES/ISC.txt`](LICENSES/ISC.txt) |
| MIT | [`LICENSES/MIT.txt`](LICENSES/MIT.txt) |
| MPL-2.0 | [`LICENSES/MPL-2.0.txt`](LICENSES/MPL-2.0.txt) |
| OFL-1.1 | [`LICENSES/OFL-1.1.txt`](LICENSES/OFL-1.1.txt) |
| Unicode-3.0 | [`LICENSES/Unicode-3.0.txt`](LICENSES/Unicode-3.0.txt) |
| Unlicense | [`LICENSES/Unlicense.txt`](LICENSES/Unlicense.txt) |
| Zlib | [`LICENSES/Zlib.txt`](LICENSES/Zlib.txt) |
| 0BSD | [`LICENSES/0BSD.txt`](LICENSES/0BSD.txt) |
| BlueOak-1.0.0 | [`LICENSES/BlueOak-1.0.0.txt`](LICENSES/BlueOak-1.0.0.txt) (development tooling only) |

If a license expression names a family that is not in this table, add the text from that
package's own distribution before publishing a release.

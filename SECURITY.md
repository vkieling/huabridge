# Security Policy

HuaBridge is an unofficial companion for Huawei watches. It handles watch credentials, the
Huawei account ID, health measurements and Bluetooth traffic, so please report suspected
vulnerabilities privately rather than in a public issue.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting for this repository:

<https://github.com/vkieling/huabridge/security/advisories/new>

If that form is unavailable, contact the maintainer ([@vkieling](https://github.com/vkieling))
through a private channel and ask for a secure way to send details.

Include, where you can:

- the affected version or commit, and the platform (macOS version, Rust/Node versions);
- a description of the impact and the conditions required to trigger it;
- reproduction steps against the simulator (`--sim`) when the issue does not need a watch;
- the smallest redacted log or snippet that shows the problem.

## What never belongs in a report

Do **not** attach, paste or link:

- `credentials.json`, `account.json` or `startup.json`;
- raw traces (`HUABRIDGE_TRACE=1` output), PacketLogger captures (`.pklg`), `.bin` files,
  `*.hci`, `*.trace` or `samples/` directories;
- Bluetooth addresses, Huawei account IDs, PINs, nonces, tokens, session or bond keys;
- health values or workout routes that identify a person.

Replace identifiers with placeholders such as `AA:BB:CC:DD:EE:FF`, `FF:FF:FF:xx:xx:xx` and
obviously fake account IDs. If a proof of concept needs the real bytes, say so in the report and
wait for a private upload channel.

## In scope

- Credential storage and lifecycle: file permissions, accidental logging, backup/restore paths,
  and the desktop app's account settings.
- Exposure of the account ID, Bluetooth identifiers, keys or health data in output, logs, crash
  reports, fixtures, commits or build artifacts.
- Bluetooth transport and the macOS helper: the NDJSON protocol, process invocation, RFCOMM
  handling, input validation and denial-of-service issues.
- The protocol, session, store, CLI and desktop code in this repository, including their
  dependencies as used here.
- Supply-chain issues in the build or release scripts.

## Out of scope

- Vulnerabilities in Huawei/Honor firmware, watches, phones, Huawei Health, macOS, or the
  third-party tools the desktop app can invoke (`yt-dlp`, `ffmpeg`, `spotdl`). Report those to
  their vendors.
- Bugs that require an attacker who already controls the user's Mac or account.
- Social-engineering, physical-access and "malicious watch" scenarios without a concrete defect
  in this project.
- Missing hardening that has no demonstrated impact.

## Response expectations

This is a volunteer project with no bug bounty and no paid support. We aim to acknowledge a
report within 7 days and to give an initial assessment within 30 days, but these are goals, not
guarantees. We will coordinate disclosure with you and credit reporters who want credit. Please
give us a reasonable window to ship a fix before publishing details.

## Safe harbour

We will not pursue legal action against researchers who act in good faith, keep within the scope
above, avoid privacy violations and device damage, and give us time to respond. Testing must use
your own devices and account.

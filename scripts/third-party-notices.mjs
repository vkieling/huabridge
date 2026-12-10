// Regenerates THIRD_PARTY_NOTICES.md and LICENSES/npm from the installed dependencies.
//
// Invoked by scripts/third-party-notices.sh. Reads only local files:
//   - cargo metadata output (workspace dependency graph)
//   - apps/desktop/ui/package-lock.json (shipped npm packages)
//   - the installed node_modules tree (license files and package metadata)
//   - ~/.cargo/registry/src (license files for Rust crates)
//
// For npm packages it copies the real license files verbatim and embeds their text in the
// notices. For Rust crates it records the copyright lines found in the crate's license files and
// relies on the generic family texts in LICENSES/; the per-crate notice is in the table.

import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const [metadataPath, lockPath, repoRoot, nodeModulesArg] = process.argv.slice(2);
if (!metadataPath || !lockPath || !repoRoot || !nodeModulesArg) {
    console.error("usage: third-party-notices.mjs <metadata.json> <package-lock.json> <repo> <node_modules>");
    process.exit(1);
}

const nodeModules = path.resolve(nodeModulesArg);
if (!fs.existsSync(nodeModules) || !fs.statSync(nodeModules).isDirectory()) {
    console.error(`node_modules directory not found: ${nodeModules}`);
    process.exit(1);
}

const metadata = JSON.parse(fs.readFileSync(metadataPath, "utf8"));
const npmLock = JSON.parse(fs.readFileSync(lockPath, "utf8"));

const licensesDir = path.join(repoRoot, "LICENSES");
const npmLicensesDir = path.join(licensesDir, "npm");

// The generated npm tree is replaced wholesale so removed packages cannot leave stale notices.
fs.rmSync(npmLicensesDir, { recursive: true, force: true });
fs.mkdirSync(npmLicensesDir, { recursive: true });

const COPYRIGHT = /copyright[^\n]{0,32}(\d{4}|\(c\)|©)/i;
const NOT_A_PACKAGE_NOTICE =
    /\[yyyy\]|\[name of copyright owner\]|<year>|<copyright holders>|Free Software Foundation/i;

function isLicenseFile(name) {
    return /^(licen[cs]e|copying|notice)/i.test(name);
}

function licenseFilesIn(directory) {
    if (!fs.existsSync(directory)) return [];
    return fs
        .readdirSync(directory)
        .filter((name) => isLicenseFile(name) && fs.statSync(path.join(directory, name)).isFile())
        .sort();
}

function copyrightLines(text) {
    const lines = [];
    for (const raw of text.split(/\r?\n/)) {
        const line = raw.replace(/\s+/g, " ").trim();
        if (!COPYRIGHT.test(line) || NOT_A_PACKAGE_NOTICE.test(line)) continue;
        if (!lines.includes(line)) lines.push(line);
    }
    return lines;
}

function textFileLines(file) {
    // Inline license text with LF line endings. The copies under LICENSES/npm keep their bytes.
    return fs.readFileSync(file, "utf8").replace(/\r\n?/g, "\n");
}

function markdownCell(value) {
    return value.replace(/\\/g, "\\\\").replace(/\|/g, "\\|").replace(/\r?\n/g, "<br>");
}

function fence(text) {
    const body = text.endsWith("\n") ? text : `${text}\n`;
    return `\`\`\`\`text\n${body}\`\`\`\``;
}

function authorOf(pkg) {
    const author = pkg.author;
    if (!author) return "";
    if (typeof author === "string") return author;
    return [author.name, author.email && `<${author.email}>`].filter(Boolean).join(" ");
}

function packagePathFromLock(lockPathKey) {
    return lockPathKey.replace(/^node_modules\//, "");
}

function packageNameFromLock(lockPathKey, pkg) {
    if (pkg.name) return pkg.name;
    const withoutRoot = lockPathKey.replace(/^node_modules\//, "");
    const marker = "node_modules/";
    const index = withoutRoot.lastIndexOf(marker);
    return index === -1 ? withoutRoot : withoutRoot.slice(index + marker.length);
}

function npmLicensePath(name, version, file) {
    return path.join(npmLicensesDir, `${name}@${version}`, file);
}

function relativeLink(absolute) {
    return path.relative(repoRoot, absolute).split(path.sep).join("/");
}

// --- Shipped npm packages ------------------------------------------------------------------

const npmPackages = Object.entries(npmLock.packages || {})
    .filter(([lockPathKey, pkg]) => lockPathKey !== "" && !pkg.dev && !pkg.devOptional)
    .map(([lockPathKey, pkg]) => ({
        lockPathKey,
        name: packageNameFromLock(lockPathKey, pkg),
        version: pkg.version || "UNKNOWN",
        license: pkg.license || "UNKNOWN",
    }))
    .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const npmSections = [];
for (const pkg of npmPackages) {
    const packageDir = path.join(nodeModules, packagePathFromLock(pkg.lockPathKey));
    if (!fs.existsSync(packageDir)) {
        console.error(`package listed in the lockfile is not installed: ${pkg.name}`);
        process.exit(1);
    }
    const packageJson = JSON.parse(fs.readFileSync(path.join(packageDir, "package.json"), "utf8"));
    if (packageJson.version !== pkg.version) {
        console.error(
            `installed version of ${pkg.name} is ${packageJson.version}, lockfile says ${pkg.version}`,
        );
        process.exit(1);
    }

    const files = licenseFilesIn(packageDir);
    const copied = [];
    const notices = [];

    for (const file of files) {
        const source = path.join(packageDir, file);
        const destination = npmLicensePath(pkg.name, pkg.version, file);
        fs.mkdirSync(path.dirname(destination), { recursive: true });
        fs.copyFileSync(source, destination);
        const text = textFileLines(source);
        copied.push({ file, destination, text });
        notices.push(...copyrightLines(text));
    }

    if (!files.length) {
        for (const readme of fs.readdirSync(packageDir).filter((name) => /^readme/i.test(name))) {
            notices.push(...copyrightLines(textFileLines(path.join(packageDir, readme))));
        }
        const author = authorOf(packageJson);
        const noticeFile = path.join(npmLicensesDir, `${pkg.name}@${pkg.version}`, "PACKAGE-NOTICE.txt");
        fs.mkdirSync(path.dirname(noticeFile), { recursive: true });
        const notice = [
            `Package: ${pkg.name}@${pkg.version}`,
            `license (package.json): ${pkg.license}`,
            author ? `author (package.json): ${author}` : "author (package.json): not stated",
            "",
            "This package does not ship a LICENSE file. The license terms declared by the package",
            `are the ${pkg.license} terms reproduced in LICENSES/.`,
            ...(notices.length
                ? [
                      "",
                      "Copyright notice(s) found in the package files:",
                      "",
                      ...notices.map((line) => `- ${line}`),
                  ]
                : []),
            "",
        ].join("\n");
        fs.writeFileSync(noticeFile, notice);
        copied.push({ file: "PACKAGE-NOTICE.txt", destination: noticeFile, text: notice });
    }

    const copyrightBlock = notices.length
        ? notices.map((line) => `- ${line}`).join("\n")
        : `No copyright line is shipped in the package files.${
              authorOf(packageJson) ? ` package.json author: ${authorOf(packageJson)}.` : ""
          }`;

    const textBlocks = copied
        .map(
            ({ file, destination, text }) =>
                `**${file}** ([verbatim file](${relativeLink(destination)}))\n\n${fence(text)}`,
        )
        .join("\n\n");

    npmSections.push(
        [
            `### \`${pkg.name}\` ${pkg.version} — ${pkg.license}`,
            "",
            "Copyright notice(s) from the shipped package:",
            "",
            copyrightBlock,
            "",
            textBlocks,
            "",
        ].join("\n"),
    );
}

// --- Rust crates ---------------------------------------------------------------------------

const cargoHome = process.env.CARGO_HOME || path.join(os.homedir(), ".cargo");
const registryRoot = path.join(cargoHome, "registry", "src");
if (!fs.existsSync(registryRoot)) {
    console.error(`cargo registry sources not found: ${registryRoot}`);
    process.exit(1);
}
const registryIndexes = fs
    .readdirSync(registryRoot)
    .filter((name) => fs.statSync(path.join(registryRoot, name)).isDirectory())
    .sort();

function cargoSourceDir(name, version) {
    for (const index of registryIndexes) {
        const directory = path.join(registryRoot, index, `${name}-${version}`);
        if (fs.existsSync(directory)) return directory;
    }
    return null;
}

const workspace = new Set(metadata.workspace_members);
const crates = metadata.packages
    .filter((pkg) => !workspace.has(pkg.id))
    .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const crateRows = [];
for (const crate of crates) {
    const directory = cargoSourceDir(crate.name, crate.version);
    if (!directory) {
        console.error(`crate source not found offline: ${crate.name}-${crate.version}`);
        process.exit(1);
    }
    const notices = [];
    for (const file of licenseFilesIn(directory)) {
        notices.push(...copyrightLines(textFileLines(path.join(directory, file))));
    }
    const authors = Array.isArray(crate.authors) ? crate.authors.join(", ") : "";
    const notice = notices.length
        ? notices.join("<br>")
        : `${authors ? `Cargo.toml authors: ${authors}` : "No copyright line in the shipped license files."}`;
    crateRows.push(
        `| \`${crate.name}\` | ${crate.version} | ${crate.license || "UNKNOWN"} | ${markdownCell(
            notice,
        )} |`,
    );
}

// --- Output --------------------------------------------------------------------------------

process.stdout.write(`# Third-party notices

HuaBridge is licensed under AGPL-3.0-or-later; see [\`LICENSE\`](LICENSE) and
[\`NOTICE.md\`](NOTICE.md). The components below keep their own licenses.

This file is generated from \`Cargo.lock\` and \`apps/desktop/ui/package-lock.json\`. Do not edit it
by hand. Regenerate it with:

\`\`\`sh
scripts/third-party-notices.sh
\`\`\`

If the worktree has no installed \`node_modules\`, point the generator at an installed tree:

\`\`\`sh
scripts/third-party-notices.sh /path/to/HuaBridge/apps/desktop/ui/node_modules
\`\`\`

The generator runs \`cargo metadata --format-version 1 --locked\` and reads the local npm lockfile,
the installed \`node_modules\` tree and the local Cargo registry sources. It does not use the
network. It lists every package in the locked Rust dependency graph (all target platforms,
including test and build dependencies) and every production package in the desktop UI lockfile.
Development-only Node packages are not shipped and are not enumerated.

For the shipped npm packages, the copyright lines and the full license text are reproduced below
from the installed packages (or their README/package metadata, when no license file is shipped);
the verbatim files are also copied to \`LICENSES/npm/\`. For Rust
crates, the table records the copyright line from each crate's own license files where one is
present, and the license terms are the family texts in \`LICENSES/\`. No dependency source code is
vendored in this repository, so each package's own copyright notices stay with its source
distribution.

## Bundled or vendored assets

| Component | Version | License | Notes |
|---|---|---|---|
| IBM Plex Sans / IBM Plex Mono | 5.3.0 | OFL-1.1 | Shipped by the desktop UI through \`@fontsource/ibm-plex-sans\` and \`@fontsource/ibm-plex-mono\`; the actual IBM copyright and OFL text are below and under \`LICENSES/npm/\`. |
| MapLibre GL JS | 6.19.0 | BSD-3-Clause | Route-map renderer; its actual BSD license and bundled third-party notices are below and under \`LICENSES/npm/\`. |
| uPlot | 1.6.32 | MIT | Chart renderer; its actual MIT text is below and under \`LICENSES/npm/\`. |
| React, React DOM, React Router, TanStack Query, Radix Dialog, Tauri API, TSLib | see npm sections | MIT (Tauri API: Apache-2.0 OR MIT; TSLib: 0BSD) | Front-end runtime; actual notices are below. |
| Tabler Icons path data | 3.52.0 | MIT | Vendored \`<path>\` geometry only, in \`WorkoutKindIcon.tsx\`, \`MusicTabIcon.tsx\` and the folder glyph of \`site/assets/providers/files.svg\`; the actual MIT text is in \`apps/desktop/ui/src/components/TABLER_ICONS_LICENSE.md\`. |
| Simple Icons path data (Spotify, YouTube, Apple Music, Pocket Casts) | 16.40.0 | CC0-1.0 | Vendored \`<path>\` geometry only, in \`MusicTabIcon.tsx\` (Pocket Casts, Apple Music) and as the white glyphs of the app-tile marks under \`branding/providers/\` and \`site/assets/providers/\` (tile wrappers are local); the CC0 text and the Simple Icons statement are in \`apps/desktop/ui/src/components/TABLER_ICONS_LICENSE.md\`. |

## Rust dependencies

The license column is the SPDX expression declared by the crate. The last column is the copyright
line from the crate's own license files where they provide one; otherwise it names the
\`Cargo.toml\` authors. The full terms for each license family are in \`LICENSES/\`.

| Crate | Version | License | Copyright notice |
|---|---|---|---|
${crateRows.join("\n")}

## Desktop UI production dependencies (npm)

Each section below is one package that ships in the desktop bundle. The copyright lines and the
license text are read from the installed package; the license files are copied verbatim to
\`LICENSES/npm/<package>@<version>/\`.

${npmSections.join("\n")}

## License texts

The Rust dependency table above uses these family texts. Shipped npm packages additionally have
their own verbatim files under \`LICENSES/npm/\`.

| SPDX identifier | Text |
|---|---|
| AGPL-3.0-or-later | [\`LICENSES/AGPL-3.0-or-later.txt\`](LICENSES/AGPL-3.0-or-later.txt) |
| Apache-2.0 | [\`LICENSES/Apache-2.0.txt\`](LICENSES/Apache-2.0.txt) |
| Apache-2.0 WITH LLVM-exception | [\`LICENSES/Apache-2.0-LLVM-exception.txt\`](LICENSES/Apache-2.0-LLVM-exception.txt) |
| BSD-2-Clause | [\`LICENSES/BSD-2-Clause.txt\`](LICENSES/BSD-2-Clause.txt) |
| BSD-3-Clause | [\`LICENSES/BSD-3-Clause.txt\`](LICENSES/BSD-3-Clause.txt) |
| BSL-1.0 | [\`LICENSES/BSL-1.0.txt\`](LICENSES/BSL-1.0.txt) |
| CC0-1.0 | [\`LICENSES/CC0-1.0.txt\`](LICENSES/CC0-1.0.txt) |
| CDLA-Permissive-2.0 | [\`LICENSES/CDLA-Permissive-2.0.txt\`](LICENSES/CDLA-Permissive-2.0.txt) |
| ISC | [\`LICENSES/ISC.txt\`](LICENSES/ISC.txt) |
| MIT | [\`LICENSES/MIT.txt\`](LICENSES/MIT.txt) |
| MPL-2.0 | [\`LICENSES/MPL-2.0.txt\`](LICENSES/MPL-2.0.txt) |
| OFL-1.1 | [\`LICENSES/OFL-1.1.txt\`](LICENSES/OFL-1.1.txt) |
| Unicode-3.0 | [\`LICENSES/Unicode-3.0.txt\`](LICENSES/Unicode-3.0.txt) |
| Unlicense | [\`LICENSES/Unlicense.txt\`](LICENSES/Unlicense.txt) |
| Zlib | [\`LICENSES/Zlib.txt\`](LICENSES/Zlib.txt) |
| 0BSD | [\`LICENSES/0BSD.txt\`](LICENSES/0BSD.txt) |
| BlueOak-1.0.0 | [\`LICENSES/BlueOak-1.0.0.txt\`](LICENSES/BlueOak-1.0.0.txt) (development tooling only) |

If a license expression names a family that is not in this table, add the text from that
package's own distribution before publishing a release.
`);

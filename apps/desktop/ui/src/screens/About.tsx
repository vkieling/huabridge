/**
 * About HuaBridge: identity, licence, source and the notices that ship with the bundle.
 *
 * The version comes from the running Tauri bundle (`about`), and the notices from the bundled
 * resource (`third_party_notices`); neither value is copied into the front end. Both addresses use
 * [`ExternalLink`], so the webview hands them to the system browser instead of navigating away from
 * the app.
 *
 * The page is deliberately local and works without a watch or Bluetooth.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { dataSource, errorMessage } from "../data";
import { keys } from "../lib/keys";
import { ExternalLink } from "../components/ExternalLink";
import { ErrorBlock, LoadingBlock, PageHeader, Panel, Pill } from "../components/ui";

/** The no-affiliation sentence the project's NOTICE.md and CLI both use. */
export const NO_AFFILIATION =
  "Unofficial; not affiliated with Huawei, Honor, Google/YouTube, Spotify, Apple or Pocket Casts.";

/** The addresses open in the system browser through the desktop navigation guard. */
export const SOURCE_REPOSITORY = "https://github.com/vkieling/huabridge";
export const GADGETBRIDGE_REPOSITORY = "https://codeberg.org/Freeyourgadget/Gadgetbridge";

export default function About() {
  const about = useQuery({ queryKey: keys.about, queryFn: () => dataSource.about() });
  const [noticesOpen, setNoticesOpen] = useState(false);
  const info = about.data;

  return (
    <>
      <PageHeader
        title="About HuaBridge"
        subtitle={info?.tagline ?? "An unofficial desktop and CLI companion for Huawei watches"}
      />

      <div className="section">
        <Panel title="This copy" note="Read from the running app bundle.">
          <div className="settings-panel settings-panel-flat">
            <div className="settings-field">
              <div>
                <div className="settings-field-label">Application</div>
                <div className="settings-field-hint">
                  {info?.name ?? "HuaBridge"} · desktop app and the huabridge-fit CLI
                </div>
              </div>
              <div className="settings-field-value">
                <Pill tone="outline">Version {info?.version ?? "…"}</Pill>
              </div>
            </div>

            <div className="settings-field">
              <div>
                <div className="settings-field-label">Licence</div>
                <div className="settings-field-hint">
                  Free software under the GNU Affero General Public License. The full text ships in
                  the bundle as <span className="mono">LICENSE</span>.
                </div>
              </div>
              <div className="settings-field-value">
                <Pill tone="outline">{info?.license ?? "AGPL-3.0-or-later"}</Pill>
              </div>
            </div>

            <div className="settings-field">
              <div>
                <div className="settings-field-label">Source code</div>
                <div className="settings-field-hint">
                  The repository and issue tracker. Opens in your browser.
                </div>
              </div>
              <div className="settings-field-value">
                <ExternalLink
                  className="mono about-url"
                  href={info?.sourceUrl ?? SOURCE_REPOSITORY}
                >
                  {info?.sourceUrl ?? SOURCE_REPOSITORY}
                </ExternalLink>
              </div>
            </div>
          </div>

          {about.isError ? (
            <p className="settings-field-hint neg" role="alert">
              The running version could not be read: {errorMessage(about.error)}
            </p>
          ) : null}

          <div className="notice" role="note">
            <div>
              <strong>{NO_AFFILIATION}</strong> Product names, logos and trademarks — including
              Huawei, Honor, Watch Fit, Google, YouTube, YouTube Music, Spotify, Apple, Apple Music
              and Pocket Casts — belong to their respective owners and are used only to identify
              the devices and services involved.
            </div>
          </div>

          <p className="settings-field-hint">
            HuaBridge reads activity, sleep and workouts from a Huawei watch over Bluetooth, keeps
            them on this Mac, and can send music and watchfaces to the watch. It is provided as is,
            without warranty; back up what matters and keep Huawei Health working.
          </p>
        </Panel>
      </div>

      <div className="section">
        <Panel title="Credits" note="Where the protocol knowledge and the visual assets come from.">
          <div className="stack">
            <p>
              The Huawei watch protocol knowledge in HuaBridge is derived from{" "}
              <strong>Gadgetbridge</strong>, an independent free-software project licensed under
              AGPL-3.0-or-later. The authentication, HiChain, packet, command-session and data-reader
              behaviour was ported to Rust and modified in 2026. Gadgetbridge is not affiliated with
              HuaBridge and does not endorse it.
            </p>
            <p>
              <ExternalLink className="mono about-url" href={GADGETBRIDGE_REPOSITORY}>
                {GADGETBRIDGE_REPOSITORY}
              </ExternalLink>
            </p>
            <p>
              The desktop UI ships IBM Plex Sans and IBM Plex Mono, and uses icon paths from Tabler
              Icons and Simple Icons. Each keeps its own licence; the copyright lines and full texts
              are in the third-party notices.
            </p>
          </div>
        </Panel>
      </div>

      <div className="section">
        <Panel
          title="Third-party notices"
          note="Generated from Cargo.lock and the desktop UI lockfile."
          actions={
            <button
              type="button"
              className="btn btn-sm"
              aria-haspopup="dialog"
              onClick={() => setNoticesOpen(true)}
            >
              Open notices
            </button>
          }
        >
          <p className="settings-field-hint">
            <span className="mono">THIRD_PARTY_NOTICES.md</span> lists every Rust crate and shipped
            npm package with its copyright line and licence. The full licence texts are collected
            under <span className="mono">LICENSES/</span>. Both travel inside the app bundle, next to
            this screen&apos;s backend.
          </p>
        </Panel>
      </div>

      <ThirdPartyNoticesDialog open={noticesOpen} onClose={() => setNoticesOpen(false)} />
    </>
  );
}

/** The full notices document in a scrollable dialog; the file is read only when it opens. */
export function ThirdPartyNoticesDialog({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const notices = useQuery({
    queryKey: keys.notices,
    queryFn: () => dataSource.thirdPartyNotices(),
    enabled: open,
    staleTime: Infinity,
  });

  return (
    <Dialog.Root open={open} onOpenChange={(next) => (next ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog dialog-notices"
          aria-describedby="notices-dialog-sub"
        >
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">Third-party notices</Dialog.Title>
              <Dialog.Description className="dialog-sub" id="notices-dialog-sub">
                The licence and copyright notices for the dependencies, fonts and icon paths that
                ship with this build.
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="btn btn-sm">
                Close
              </button>
            </Dialog.Close>
          </div>

          {notices.isPending ? (
            <LoadingBlock rows={8} label="Loading third-party notices" />
          ) : notices.isError ? (
            <ErrorBlock
              title="The notices could not be read"
              message={`${errorMessage(notices.error)} Reinstall the app from a complete bundle, or open THIRD_PARTY_NOTICES.md in the source repository.`}
              onRetry={() => void notices.refetch()}
            />
          ) : (
            <div className="notices-scroll" tabIndex={0} role="region" aria-label="Third-party notices text">
              <pre className="notices-text">{notices.data}</pre>
            </div>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

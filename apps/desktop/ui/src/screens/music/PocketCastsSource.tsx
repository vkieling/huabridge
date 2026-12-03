/**
 * The Pocket Casts source: consent, sign-in, episode lists, downloads and the existing upload.
 *
 * Pocket Casts has no official API. The Rust provider module talks to the community-documented
 * endpoints and downloads each episode's publisher enclosure to a temporary file; this panel only
 * shows lists and starts the confirmed batch. The token never reaches the webview: the panel sees
 * `signedIn`, `consentAccepted` and a note, nothing else.
 *
 * Privacy choices in this file:
 * - the one-time network notice is shown before the sign-in form, and the backend refuses every
 *   network command until it is stored;
 * - the e-mail and password live in uncontrolled inputs and are read only in the submit handler;
 *   the password field is cleared before the request is awaited, and neither value is logged or
 *   stored;
 * - episode rows show public feed metadata only. The enclosure URL is handed to the backend but
 *   never displayed.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";

import { ErrorBlock, LoadingBlock, LoadingRows, Panel, Pill, Segmented } from "../../components/ui";
import { dataSource, errorMessage, usingMockSource } from "../../data";
import { formatBytes, formatDate, formatDuration, formatInt } from "../../data/format";
import type { ProviderArchiveItem, ProviderItem, ProviderPlaylist } from "../../data/types";
import { keys } from "../../lib/keys";
import { MUSIC_NOT_READ, MUSIC_UNSUPPORTED } from "../../lib/music";
import {
  checkTrackFit,
  downloadAsUploadProgress,
  estimateTransferSeconds,
  providerFileName,
} from "../../lib/music-sources";
import type { TransferJob } from "../../lib/transfer-queue";
import type { MusicSourceProps, UploadProviderEpisodeFn } from "./sources";
import { SourcePanelTitle } from "./sources";
import ArchiveDialog from "./ArchiveDialog";
import UploadDialog from "./UploadDialog";
import type { PendingUpload } from "./UploadDialog";
import { RowThumbnail } from "./RowThumbnail";

const PROVIDER = "pocket-casts" as const;
const LIST_OPTIONS = [
  { value: "up-next" as const, label: "Up Next" },
  { value: "new-releases" as const, label: "New releases" },
  { value: "podcasts" as const, label: "Podcasts" },
  { value: "playlists" as const, label: "Playlists" },
];

/**
 * How long the current list is considered fresh.
 *
 * The Music tab stays mounted while another tab is open, so the list query is disabled rather than
 * unmounted. React Query refetches it when the tab becomes active again only once this window has
 * passed; a quick tab switch is not a request. The explicit Refresh button calls `refetch` and
 * bypasses this window.
 */
export const POCKET_CASTS_LIST_STALE_MS = 30_000;

/** Pocket Casts needs to know whether its Music tab is the visible one; hidden panels fetch nothing. */
export interface PocketCastsSourceProps extends MusicSourceProps {
  active?: boolean;
}

/** One checked episode and the file name the dialog and queue row show. */
export interface SelectedProviderEpisode {
  item: ProviderItem;
  fileName: string;
}

let nextProviderJob = 0;

/**
 * Builds the confirmed queue jobs for a Pocket Casts batch.
 *
 * Every job sets `confirmed: true`; the dialog is the only caller. The job ID carries a counter as
 * well as the episode ID, so selecting the same episode again after a finished batch is not
 * silently ignored by the queue's duplicate-ID rule.
 */
export function buildProviderJobs(
  items: SelectedProviderEpisode[],
  upload: UploadProviderEpisodeFn,
): TransferJob[] {
  return items.map(({ item, fileName }) => {
    const started = Date.now();
    nextProviderJob += 1;
    return {
      id: `pocket-casts-${item.id}-${nextProviderJob}`,
      label: fileName,
      detail: `${item.title} · ${item.artist}`,
      bytes: item.sizeBytes ?? 0,
      run: (onProgress) =>
        upload(
          {
            provider: PROVIDER,
            episodeId: item.id,
            url: item.url,
            title: item.title,
            artist: item.artist,
            expectedSizeBytes: item.sizeBytes,
            expectedFormat: item.format,
            confirmed: true,
            // The dialog is the only caller, and it shows the experimental warning first.
            experimentalConfirmed: true,
          },
          (download) =>
            onProgress(downloadAsUploadProgress(download, Date.now() - started)),
          onProgress,
        ),
    };
  });
}

function fileNameOf(item: ProviderItem): string {
  return providerFileName(item.artist, item.title, item.format ?? "");
}

/** The Manual/Smart badge, shared by a playlist row and the playlist's episode heading. */
function PlaylistKind({ kind }: { kind: ProviderPlaylist["kind"] }) {
  return (
    <Pill tone={kind === "manual" ? "outline" : "accent"}>
      {kind === "manual" ? "Manual" : "Smart"}
    </Pill>
  );
}

/** The count line a playlist row and its episode heading both show. */
function playlistSummary(playlist: ProviderPlaylist): string {
  const count =
    playlist.episodeCount !== null
      ? `${playlist.episodeCount} ${playlist.episodeCount === 1 ? "episode" : "episodes"}`
      : "Episodes follow the smart rules";
  return `${count}${playlist.ignoredRules ? " · Download rules are ignored" : ""}`;
}

export default function PocketCastsSource({
  active = true,
  ...props
}: PocketCastsSourceProps) {
  const queryClient = useQueryClient();
  // Status is a local read with no network work, but a hidden panel must not answer a broad
  // invalidation either: disabling the observer keeps the hidden tab quiet until it is visible.
  const status = useQuery({
    queryKey: keys.providerStatus(PROVIDER),
    queryFn: () => dataSource.providerStatus(PROVIDER),
    enabled: active,
  });
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  function refreshAll() {
    void queryClient.invalidateQueries({ queryKey: [keys.providers[0], PROVIDER] });
  }

  async function acceptNotice() {
    setBusy(true);
    setFailure(null);
    try {
      await dataSource.acceptProviderNotice(PROVIDER);
      refreshAll();
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function signOut() {
    setBusy(true);
    setFailure(null);
    try {
      await dataSource.providerSignOut(PROVIDER);
      refreshAll();
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  if (status.isPending) {
    return (
      <Panel title={<SourcePanelTitle tab="pocket-casts" label="Pocket Casts" />}>
        <LoadingBlock label="Reading the Pocket Casts account" />
      </Panel>
    );
  }

  if (status.isError) {
    return (
      <Panel title={<SourcePanelTitle tab="pocket-casts" label="Pocket Casts" />}>
        <ErrorBlock
          title="The Pocket Casts account could not be read"
          message={errorMessage(status.error)}
        />
        <div className="inline" style={{ marginTop: 12 }}>
          <button type="button" className="btn" onClick={() => void status.refetch()}>
            Try again
          </button>
        </div>
      </Panel>
    );
  }

  const account = status.data;

  if (!account.consentAccepted) {
    return <ConsentNotice busy={busy} failure={failure} onAccept={() => void acceptNotice()} />;
  }

  if (!account.signedIn) {
    return (
      <SignInPanel
        busy={busy}
        failure={failure}
        onSubmit={async (email, password) => {
          setBusy(true);
          setFailure(null);
          try {
            await dataSource.pocketCastsSignIn(email, password);
            refreshAll();
          } catch (error) {
            setFailure(errorMessage(error));
            // The backend has already cleared an expired token; refresh so the panel can show
            // the sign-in form rather than a stale signed-in header.
            refreshAll();
          } finally {
            setBusy(false);
          }
        }}
      />
    );
  }

  return (
    <ProviderBrowser
      {...props}
      active={active}
      demo={account.demo}
      demoNote={account.note}
      signingOut={busy}
      failure={failure}
      onSignOut={() => void signOut()}
      onExpired={signOut}
    />
  );
}

function ConsentNotice({
  busy,
  failure,
  onAccept,
}: {
  busy: boolean;
  failure: string | null;
  onAccept: () => void;
}) {
  return (
    <Panel title={<SourcePanelTitle tab="pocket-casts" label="Pocket Casts" />} note="One-time network notice">
      <div className="stack">
        <div className="notice">
          <div>
            <strong>Pocket Casts needs network access.</strong> Before this panel can sign in or
            list anything, the app will contact <span className="mono">api.pocketcasts.com</span>{" "}
            with the e-mail and password you enter, and{" "}
            <span className="mono">podcast-api.pocketcasts.com</span> for public show and episode
            lists. Downloading an episode requests the audio from that publisher's own server,
            which can see this computer's IP address and the request. Pocket Casts has no official
            public API, so these community-documented endpoints can change without notice.
          </div>
        </div>
        <ul className="stack-sm note-text">
          <li>Only the session token is stored, in a mode-0600 file under this computer's config.</li>
          <li>The password is used once for sign-in and is never stored or logged.</li>
          <li>
            Accounts created with Google or Apple sign-in have no Pocket Casts password, so this
            panel cannot sign them in.
          </li>
          <li>
            Pocket Casts' own terms may restrict automated access to its service and downloading
            episodes; this app is not affiliated with Pocket Casts, and you are responsible for
            complying with those terms.
          </li>
          <li>Nothing is requested from Pocket Casts until you accept this notice.</li>
        </ul>
        {failure ? <ErrorBlock title="The notice could not be saved" message={failure} /> : null}
        <div className="inline">
          <button type="button" className="btn btn-primary" onClick={onAccept} disabled={busy}>
            {busy ? "Saving…" : "I understand, enable Pocket Casts"}
          </button>
          <span className="small muted">You can keep using Files without this.</span>
        </div>
      </div>
    </Panel>
  );
}

function SignInPanel({
  busy,
  failure,
  onSubmit,
}: {
  busy: boolean;
  failure: string | null;
  onSubmit: (email: string, password: string) => Promise<void>;
}) {
  const email = useRef<HTMLInputElement>(null);
  const password = useRef<HTMLInputElement>(null);

  return (
    <Panel title={<SourcePanelTitle tab="pocket-casts" label="Pocket Casts" />} note="Sign in to your own account">
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const emailValue = email.current?.value.trim() ?? "";
          const passwordValue = password.current?.value ?? "";
          // Clear the password before the request is awaited: it is never a React value and never
          // survives the submit handler.
          if (password.current) password.current.value = "";
          void onSubmit(emailValue, passwordValue);
        }}
      >
        <p className="note-text">
          Use the e-mail and password you sign in to the Pocket Casts web player with. Accounts
          created with Google or Apple sign-in have no Pocket Casts password, so they cannot sign
          in here.
        </p>
        <label className="field">
          <span className="field-label">E-mail</span>
          <input
            ref={email}
            className="input"
            type="email"
            name="pocketcasts-email"
            autoComplete="username"
            spellCheck={false}
            required
            disabled={busy}
          />
        </label>
        <label className="field">
          <span className="field-label">Password</span>
          <input
            ref={password}
            className="input"
            type="password"
            name="pocketcasts-password"
            autoComplete="current-password"
            required
            disabled={busy}
          />
        </label>
        <p className="small muted">
          The password is sent once to api.pocketcasts.com. This app stores only the returned
          session token and never writes the password to disk, a log or a trace.
        </p>
        {failure ? <ErrorBlock title="Sign-in failed" message={failure} /> : null}
        <div className="inline">
          <button type="submit" className="btn btn-primary" disabled={busy}>
            {busy ? "Signing in…" : "Sign in to Pocket Casts"}
          </button>
          <span className="small muted">The account stays on this computer until you sign out.</span>
        </div>
      </form>
    </Panel>
  );
}

type ListView = "up-next" | "new-releases" | "podcasts" | "playlists";

function ProviderBrowser({
  active,
  library,
  unsupported,
  syncBusy,
  note,
  uploadProviderEpisode,
  enqueue,
  experimental,
  modelName,
  blockedReason,
  demo,
  demoNote,
  signingOut,
  failure,
  onSignOut,
  onExpired,
}: MusicSourceProps & {
  active: boolean;
  demo: boolean;
  demoNote: string | null;
  signingOut: boolean;
  failure: string | null;
  onSignOut: () => void;
  onExpired: () => Promise<void>;
}) {
  const queryClient = useQueryClient();
  const [search] = useSearchParams();
  const screenshotConfirm = usingMockSource && search.get("provider") === "confirm";
  const [view, setView] = useState<ListView>("up-next");
  // The opened row itself, not only its id: the episode list heading keeps the title, the
  // playlist kind and its download-rule note even while the list request is in flight.
  const [podcast, setPodcast] = useState<ProviderItem | null>(null);
  const [playlist, setPlaylist] = useState<ProviderPlaylist | null>(null);
  const podcastId = podcast?.id ?? null;
  const playlistId = playlist?.id ?? null;
  const [selected, setSelected] = useState<string[]>([]);
  const [confirm, setConfirm] = useState<{ signature: string } | null>(null);
  const [prunedVersion, setPrunedVersion] = useState<string | null>(null);
  const [screenshotDismissed, setScreenshotDismissed] = useState(false);
  const [archiveTarget, setArchiveTarget] = useState<ProviderArchiveItem[] | null>(null);
  const [archiveBusy, setArchiveBusy] = useState(false);
  const [archiveFailure, setArchiveFailure] = useState<string | null>(null);
  const [archivedNotice, setArchivedNotice] = useState<ProviderArchiveItem[] | null>(null);

  // Only the list the tab currently shows is enabled. A hidden panel keeps its mounted state,
  // query cache, selection and scroll position, but starts no request and polls nothing. The
  // shared stale window makes a quick tab switch free; the explicit Refresh button below bypasses
  // it with `refetch`.
  const upNext = useQuery({
    queryKey: keys.providerList(PROVIDER, "up-next"),
    queryFn: () => dataSource.providerUpNext(PROVIDER),
    enabled: active && view === "up-next",
    staleTime: POCKET_CASTS_LIST_STALE_MS,
    refetchOnWindowFocus: false,
  });
  const newReleases = useQuery({
    queryKey: keys.providerList(PROVIDER, "new-releases"),
    queryFn: () => dataSource.providerNewReleases(PROVIDER),
    enabled: active && view === "new-releases",
    staleTime: POCKET_CASTS_LIST_STALE_MS,
    refetchOnWindowFocus: false,
  });
  const podcasts = useQuery({
    queryKey: keys.providerList(PROVIDER, "podcasts"),
    queryFn: () => dataSource.providerSubscriptions(PROVIDER),
    enabled: active && view === "podcasts" && podcastId === null,
    staleTime: POCKET_CASTS_LIST_STALE_MS,
    refetchOnWindowFocus: false,
  });
  const episodes = useQuery({
    queryKey: keys.providerEpisodes(PROVIDER, podcastId ?? ""),
    queryFn: () => dataSource.providerPodcastEpisodes(PROVIDER, podcastId ?? ""),
    enabled: active && view === "podcasts" && podcastId !== null,
    staleTime: POCKET_CASTS_LIST_STALE_MS,
    refetchOnWindowFocus: false,
  });
  const playlists = useQuery({
    queryKey: keys.providerPlaylists(PROVIDER),
    queryFn: () => dataSource.providerPlaylists(PROVIDER),
    enabled: active && view === "playlists" && playlistId === null,
    staleTime: POCKET_CASTS_LIST_STALE_MS,
    refetchOnWindowFocus: false,
  });
  const playlistEpisodes = useQuery({
    queryKey: keys.providerPlaylistEpisodes(PROVIDER, playlistId ?? ""),
    queryFn: () => dataSource.providerPlaylistEpisodes(PROVIDER, playlistId ?? ""),
    enabled: active && view === "playlists" && playlistId !== null,
    staleTime: POCKET_CASTS_LIST_STALE_MS,
    refetchOnWindowFocus: false,
  });

  const list =
    view === "playlists"
      ? playlistId === null
        ? playlists
        : playlistEpisodes
      : view === "podcasts"
        ? podcastId === null
          ? podcasts
          : episodes
        : view === "up-next"
          ? upNext
          : newReleases;
  const listData = list.data as ProviderItem[] | ProviderPlaylist[] | undefined;
  const playlistList = view === "playlists" && playlistId === null;
  const items = playlistList ? [] : ((listData ?? []) as ProviderItem[]);
  const playlistsData = playlistList ? ((listData ?? []) as ProviderPlaylist[]) : [];
  const hasData = listData !== undefined;
  const listError = list.isError ? errorMessage(list.error) : null;
  const expired = listError?.includes("Sign in to Pocket Casts again.") === true;

  // A successful list update may remove a checked episode. Forget those ids for good, so an
  // episode that disappears and later reappears is not silently checked again. A failed refresh
  // leaves React Query's old data in place, so this runs only for a success (`isSuccess` is false
  // on a refetch error) and the old selection survives a transient failure.
  const listVersion = `${view}:${podcastId ?? ""}:${playlistId ?? ""}:${list.dataUpdatedAt}`;
  if (list.isSuccess && listVersion !== prunedVersion) {
    setPrunedVersion(listVersion);
    const present = new Set(items.map((item) => item.id));
    setSelected((current) => {
      const next = current.filter((id) => present.has(id));
      return next.length === current.length ? current : next;
    });
  }

  function changeView(next: ListView) {
    setView(next);
    setPodcast(null);
    setPlaylist(null);
    setSelected([]);
    setConfirm(null);
    setScreenshotDismissed(true);
  }

  function openPodcast(row: ProviderItem) {
    setPodcast(row);
    setSelected([]);
    setConfirm(null);
    setScreenshotDismissed(true);
  }

  function openPlaylist(row: ProviderPlaylist) {
    setPlaylist(row);
    setSelected([]);
    setConfirm(null);
    setScreenshotDismissed(true);
  }

  const fitFor = (item: ProviderItem) =>
    checkTrackFit(
      { sizeBytes: item.sizeBytes ?? undefined, format: item.format ?? undefined },
      library,
    );
  // The mock-only screenshot state starts with the first fitting Up Next episode checked and the
  // batch dialog open. It is derived rather than set from an effect, and it is inert in the Tauri
  // build (`usingMockSource` is false there).
  const screenshotFirst =
    screenshotConfirm && !screenshotDismissed && view === "up-next"
      ? items.find((item) => fitFor(item).ok)
      : undefined;
  // A revalidated list can drop an episode the user checked. Derive the batch from the rows that
  // are present now, so an id that no longer exists can never reach the dialog or a queued job.
  const itemIds = new Set(items.map((item) => item.id));
  const visibleSelected = selected.filter((id) => itemIds.has(id));
  const activeIds =
    visibleSelected.length > 0 ? visibleSelected : screenshotFirst ? [screenshotFirst.id] : [];
  const checked = items.filter((item) => activeIds.includes(item.id));
  const selections: SelectedProviderEpisode[] = checked.map((item) => ({
    item,
    fileName: fileNameOf(item),
  }));
  const allFit = checked.every((item) => fitFor(item).ok);
  const canAdd =
    active &&
    !expired &&
    !unsupported &&
    !syncBusy &&
    selections.length > 0 &&
    allFit &&
    checked.every((item) => item.url !== "");

  // Everything the confirmation shows or would send. A successful refresh that changes any of it
  // invalidates the open dialog, so the user must review the new batch before confirming.
  const batchSignature = JSON.stringify(
    selections.map(({ item, fileName }) => [
      item.id,
      item.url,
      item.title,
      item.artist,
      item.sizeBytes,
      item.format,
      fileName,
    ]),
  );
  const screenshotOpen = screenshotFirst !== undefined && !screenshotDismissed;
  const dialogSignature = confirm?.signature ?? (screenshotOpen ? batchSignature : null);
  const dialogCurrent =
    active &&
    !expired &&
    selections.length > 0 &&
    dialogSignature !== null &&
    dialogSignature === batchSignature;

  // The mock-only screenshot state has no stored signature. The real flow always does, so a
  // hidden tab, an expired session, or a batch-changing update clears it rather than letting the
  // same dialog pop back open when the tab returns.
  if (confirm !== null && !dialogCurrent) {
    setConfirm(null);
  }

  const pending: PendingUpload[] = selections.map(({ item, fileName }) => ({
    fileName,
    title: item.title,
    artist: item.artist,
    bytes: item.sizeBytes ?? 0,
  }));

  function refreshList() {
    // `cancelRefetch: false` keeps one manual refresh in flight instead of restarting it when the
    // list is switched away and back; an enable transition uses the same deduplicated request.
    void list.refetch({ cancelRefetch: false });
  }

  function addToWatch() {
    if (!canAdd || !dialogCurrent) return;
    enqueue(buildProviderJobs(selections, uploadProviderEpisode));
    setSelected([]);
    setConfirm(null);
    setScreenshotDismissed(true);
  }

  function openConfirmation() {
    if (!canAdd) return;
    setConfirm({ signature: batchSignature });
  }

  // Archives need the podcast UUID on every row. Rows from the public feed carry it; a row without
  // one is left out and the archive selection is refused rather than guessed.
  const archiveSelection: ProviderArchiveItem[] = checked.flatMap((item) =>
    item.podcastId ? [{ id: item.id, podcastId: item.podcastId }] : [],
  );
  const canArchiveSelection =
    active &&
    !syncBusy &&
    !archiveBusy &&
    checked.length > 0 &&
    archiveSelection.length === checked.length;

  async function runArchive(target: ProviderArchiveItem[], archive: boolean) {
    setArchiveBusy(true);
    setArchiveFailure(null);
    try {
      await dataSource.providerArchiveEpisodes(PROVIDER, target, archive);
      setArchiveTarget(null);
      setSelected([]);
      if (archive) setArchivedNotice(target);
      else setArchivedNotice(null);
      void queryClient.invalidateQueries({ queryKey: [keys.providers[0], PROVIDER] });
    } catch (error) {
      setArchiveFailure(errorMessage(error));
    } finally {
      setArchiveBusy(false);
    }
  }

  return (
    <Panel
      title={<SourcePanelTitle tab="pocket-casts" label="Pocket Casts" />}
      note={note}
      actions={
        <button type="button" className="btn btn-sm" onClick={onSignOut} disabled={signingOut}>
          {signingOut ? "Signing out…" : "Sign out"}
        </button>
      }
    >
      <div className="stack">
        {demo ? (
          <div className="notice notice-accent" role="status">
            <div>
              <strong>Demo mode.</strong>{" "}
              {demoNote ?? "These are synthetic episodes; no request leaves this computer."} Uploads go
              to the simulator with a generated one-second silence.
            </div>
          </div>
        ) : null}

        {failure ? <ErrorBlock title="Pocket Casts could not sign out" message={failure} /> : null}
        {unsupported ? (
          <div className="notice notice-warning" role="alert">
            <div>{MUSIC_UNSUPPORTED}</div>
          </div>
        ) : !library.synced ? (
          <div className="notice notice-warning" role="alert">
            <div>{MUSIC_NOT_READ} You can still browse episodes here.</div>
          </div>
        ) : null}

        <div className="spread">
          <Segmented label="Pocket Casts lists" value={view} options={LIST_OPTIONS} onChange={changeView} />
          <div className="inline">
            {view === "podcasts" && podcastId !== null ? (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  setPodcast(null);
                  setSelected([]);
                  setConfirm(null);
                  setScreenshotDismissed(true);
                }}
              >
                All podcasts
              </button>
            ) : null}
            {view === "playlists" && playlistId !== null ? (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  setPlaylist(null);
                  setSelected([]);
                  setConfirm(null);
                  setScreenshotDismissed(true);
                }}
              >
                All playlists
              </button>
            ) : null}
            <button
              type="button"
              className="btn btn-sm"
              aria-label="Refresh this Pocket Casts list"
              onClick={refreshList}
              disabled={list.isFetching}
            >
              {list.isFetching ? "Refreshing…" : "Refresh"}
            </button>
          </div>
        </div>

        {view === "podcasts" && podcast !== null ? (
          <section className="stack-sm" aria-labelledby="pocket-casts-podcast-heading">
            <div>
              <h3 className="section-title" id="pocket-casts-podcast-heading">
                {podcast.title}
              </h3>
              <div className="list-sub">{podcast.artist || "Author not reported"}</div>
            </div>
          </section>
        ) : null}

        {view === "playlists" && playlist !== null ? (
          <section className="stack-sm" aria-labelledby="pocket-casts-playlist-heading">
            <div>
              <div className="inline" style={{ gap: 8, flexWrap: "wrap" }}>
                <h3 className="section-title" id="pocket-casts-playlist-heading">
                  {playlist.title}
                </h3>
                <PlaylistKind kind={playlist.kind} />
              </div>
              <div className="list-sub">{playlistSummary(playlist)}</div>
            </div>
          </section>
        ) : null}

        {list.isFetching && !hasData ? <LoadingRows label="Loading Pocket Casts" /> : null}

        {expired ? (
          <div className="stack-sm">
            <ErrorBlock title="Your Pocket Casts session expired" message={listError ?? ""} />
            <div className="inline">
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => void onExpired()}
              >
                Sign in again
              </button>
            </div>
          </div>
        ) : listError !== null ? (
          <ErrorBlock
            title={
              hasData
                ? "The Pocket Casts list could not be refreshed"
                : "The Pocket Casts list could not be read"
            }
            message={listError}
            onRetry={refreshList}
          />
        ) : null}

        {hasData && !expired && view === "podcasts" && podcastId === null ? (
          items.length === 0 ? (
            <p className="note-text">No subscribed podcasts were returned.</p>
          ) : (
            <ul className="stack-sm queue-confirm-list">
              {items.map((podcast) => (
                <li key={podcast.id} className="spread">
                  <div className="select-row" style={{ flex: 1 }}>
                    <RowThumbnail src={podcast.imageUrl} source="pocket-casts" />
                    <div className="select-row-main">
                      <div className="list-title">{podcast.title}</div>
                      <div className="list-sub">{podcast.artist || "Author not reported"}</div>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => openPodcast(podcast)}
                  >
                    Episodes
                  </button>
                </li>
              ))}
            </ul>
          )
        ) : null}

        {hasData && !expired && view === "playlists" && playlistId === null ? (
          playlistsData.length === 0 ? (
            <p className="note-text">No manual or smart playlists were returned.</p>
          ) : (
            <ul className="stack-sm queue-confirm-list">
              {playlistsData.map((playlist) => (
                <li key={playlist.id} className="spread">
                  <div className="stack-sm" style={{ gap: 2, minWidth: 0 }}>
                    <div className="inline">
                      <span className="list-title">{playlist.title}</span>
                      <PlaylistKind kind={playlist.kind} />
                    </div>
                    <div className="list-sub">{playlistSummary(playlist)}</div>
                  </div>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => openPlaylist(playlist)}
                  >
                    Episodes
                  </button>
                </li>
              ))}
            </ul>
          )
        ) : null}

        {hasData && !expired && !playlistList && (view !== "podcasts" || podcastId !== null) ? (
          items.length === 0 ? (
            <p className="note-text">
              {view === "up-next"
                ? "The Up Next queue is empty."
                : view === "new-releases"
                  ? "No new releases were returned."
                  : view === "playlists"
                    ? "This playlist returned no episodes."
                    : "This podcast returned no episodes."}
            </p>
          ) : (
            <ul className="stack-sm queue-confirm-list">
              {items.map((item) => {
                const fit = fitFor(item);
                const disabled = !fit.ok || unsupported;
                const podcastIdForItem = item.podcastId;
                return (
                  <li key={item.id}>
                    <div className="spread">
                      <label className="select-row" style={{ flex: 1 }}>
                        <input
                          type="checkbox"
                          className="row-check"
                          checked={activeIds.includes(item.id)}
                          disabled={disabled}
                          aria-label={`Select ${item.title}`}
                          onChange={(event) => {
                            setScreenshotDismissed(true);
                            setSelected((current) => {
                              const kept = current.filter((id) => itemIds.has(id));
                              return event.target.checked
                                ? [...kept, item.id]
                                : kept.filter((id) => id !== item.id);
                            });
                          }}
                        />
                        <RowThumbnail src={item.imageUrl} source="pocket-casts" />
                        <span className="select-row-main">
                          <span className="list-title">{item.title}</span>
                          <span className="list-sub">
                            {item.artist}
                            {item.publishedAt ? ` · ${formatDate(item.publishedAt.slice(0, 10))}` : ""}
                            {item.durationSeconds !== null
                              ? ` · ${formatDuration(item.durationSeconds)}`
                              : ""}
                            {item.sizeBytes !== null ? (
                              <>
                                {" · "}
                                <span title={`${formatInt(item.sizeBytes)} bytes`}>
                                  {formatBytes(item.sizeBytes)}
                                </span>
                              </>
                            ) : (
                              " · size not reported"
                            )}
                          </span>
                        </span>
                        <span className="select-row-extra">
                          <span className="inline">
                            {item.format ? (
                              <Pill tone="outline">{item.format.toUpperCase()}</Pill>
                            ) : (
                              <Pill tone="warning">Format unknown</Pill>
                            )}
                            {fit.ok && item.sizeBytes !== null ? (
                              <span className="small muted">
                                About {formatDuration(estimateTransferSeconds(item.sizeBytes))} to
                                the watch
                              </span>
                            ) : null}
                          </span>
                          {fit.ok ? null : (
                            <span className="small" role="note">
                              {fit.reasons.map((reason) => (
                                <span
                                  key={reason.code}
                                  className="small muted"
                                  style={{ display: "block" }}
                                >
                                  {reason.message}
                                </span>
                              ))}
                            </span>
                          )}
                        </span>
                      </label>
                      {podcastIdForItem ? (
                        <button
                          type="button"
                          className="btn btn-sm"
                          aria-label={`Archive ${item.title}`}
                          disabled={syncBusy || archiveBusy}
                          onClick={() => {
                            setArchiveFailure(null);
                            setArchiveTarget([{ id: item.id, podcastId: podcastIdForItem }]);
                          }}
                        >
                          Archive
                        </button>
                      ) : null}
                    </div>
                  </li>
                );
              })}
            </ul>
          )
        ) : null}

        {archivedNotice && archivedNotice.length > 0 ? (
          <div className="notice notice-accent" role="status">
            <div className="spread">
              <span>
                Archived {archivedNotice.length}{" "}
                {archivedNotice.length === 1 ? "episode" : "episodes"} in Pocket Casts.
              </span>
              <span className="inline">
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={archiveBusy}
                  onClick={() => void runArchive(archivedNotice, false)}
                >
                  {archiveBusy ? "Undoing…" : "Undo"}
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setArchivedNotice(null)}
                >
                  Dismiss
                </button>
              </span>
            </div>
          </div>
        ) : null}

        <div className="inline">
          <button
            type="button"
            className="btn btn-primary"
            onClick={openConfirmation}
            disabled={!canAdd}
          >
            Add {selections.length === 0 ? "episodes" : selections.length === 1 ? "1 episode" : `${selections.length} episodes`} to watch
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => {
              setArchiveFailure(null);
              setArchiveTarget(archiveSelection);
            }}
            disabled={!canArchiveSelection}
          >
            Archive selected
          </button>
          <span className="small muted">
            {expired
              ? "Sign in again before choosing episodes."
              : syncBusy
                ? "A sync or music delete is running. Wait for it to finish before uploading."
                : "One confirmation covers the checked batch."}
          </span>
        </div>
      </div>

      <UploadDialog
        open={dialogCurrent}
        onOpenChange={(open) => {
          if (!open) {
            setConfirm(null);
            setScreenshotDismissed(true);
          }
        }}
        uploads={pending}
        demoOn={demo}
        syncBusy={syncBusy}
        experimental={experimental}
        modelName={modelName}
        blockedReason={blockedReason}
        onConfirm={addToWatch}
      />

      <ArchiveDialog
        open={archiveTarget !== null}
        onOpenChange={(open) => {
          if (!open && !archiveBusy) {
            setArchiveTarget(null);
            setArchiveFailure(null);
          }
        }}
        count={archiveTarget?.length ?? 0}
        busy={archiveBusy}
        error={archiveFailure}
        onConfirm={() => {
          if (archiveTarget) void runArchive(archiveTarget, true);
        }}
      />
    </Panel>
  );
}

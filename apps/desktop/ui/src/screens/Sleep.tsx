/**
 * Sleep: the night list on the left, the selected night on the right.
 *
 * Basic periods name only the two documented codes (6 light, 7 deep); a dictionary night gets the
 * documented names for the file's stage numbers. Each night says which source
 * answered — the dictionary file or the basic 07/0D periods — because the two do not carry the same
 * fields.
 */

import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import {
  formatDate,
  formatDay,
  formatDayLong,
  formatDuration,
  formatInt,
  formatMinutes,
  isoClock,
  isoDateOf,
} from "../data/format";
import type { SleepNight } from "../data/types";
import { keys } from "../lib/keys";
import { findSourceStatus } from "../lib/source-status";
import { selectionIncludes, useSyncSelection } from "../lib/sync-selection";
import { Hypnogram } from "../components/charts/Hypnogram";
import { SourceStatusChip } from "../components/SourceStatus";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  PanelLink,
  Pill,
  Stat,
} from "../components/ui";

export default function Sleep() {
  const params = useParams();
  const { openSync, syncBusy, uploadBusy } = useAppActions();
  const nights = useQuery({ queryKey: keys.nights(30), queryFn: () => dataSource.sleepNights(30) });
  const syncStatus = useQuery({ queryKey: keys.syncStatus, queryFn: () => dataSource.syncStatus() });
  const sources = useQuery({ queryKey: keys.sourceStatus, queryFn: () => dataSource.sourceStatus() });
  const filesStatus = syncStatus.data?.find((row) => row.area === "files");
  const basicStatus = findSourceStatus(sources.data, "sleep-basic");
  const detailedStatus = findSourceStatus(sources.data, "files-sleep");
  // A skipped files area means the watch has no files capability; only a missing or never-successful
  // read is worth prompting a sync for. A "not read" skip (dead link, cancelled run) is not the
  // capability gate, and `lastOkAt` keeps a later failed run from hiding the nights an earlier
  // successful files read stored. Once the per-source status is known it is the better evidence:
  // `notSynced` keeps an earlier success visible, while a capability skip and a failed read are
  // different states.
  const filesUnsupported =
    detailedStatus?.state === "unsupported" ||
    (detailedStatus === undefined &&
      filesStatus?.outcome === "skipped" &&
      filesStatus.notRead !== true);
  const filesNeverSynced = detailedStatus
    ? detailedStatus.state === "notSynced" && detailedStatus.lastSuccessAt === null
    : syncStatus.isSuccess &&
      (filesStatus === undefined || (!filesUnsupported && filesStatus.lastOkAt === null));
  const detailedUnrecognized = detailedStatus?.state === "unrecognized";
  const detailedFailed = detailedStatus?.state === "failed";
  const detailedStale = detailedStatus?.state === "stale";
  const detailedEmpty = detailedStatus?.state === "empty";
  // Excluded on purpose is not the same as never reached: the prompt below must not imply that the
  // ordinary Sync now would read files when the saved selection leaves it out.
  const [syncSelection] = useSyncSelection();
  const filesIncluded = selectionIncludes(syncSelection, "files");
  const now = dataSource.now();
  const today = isoDateOf(now);
  const latest = nights.data?.[0]?.date;
  const latestNight = nights.data?.[0];
  const selected = params.date ?? latest;

  const night = useQuery({
    queryKey: keys.night(selected ?? "none"),
    queryFn: () => dataSource.sleepNight(selected as string),
    enabled: selected !== undefined,
  });

  const recordedNights = nights.data?.length ?? 0;
  const timedOnly = nights.data?.filter((entry) => entry.score === null).length ?? 0;
  const subtitle =
    recordedNights === 0
      ? "The nights the watch recorded."
      : latestNight && latestNight.date !== today
        ? `${recordedNights} ${recordedNights === 1 ? "night" : "nights"} on record · the latest is ${formatDate(latestNight.date)} · ${timedOnly} with only start and end times.`
        : `The last 30 nights · ${recordedNights} recorded · ${timedOnly} with only start and end times.`;

  return (
    <>
      <PageHeader title="Sleep" subtitle={subtitle} />

      <div
        className="inline small"
        aria-label="Sleep data sources"
        style={{ gap: 16, marginBottom: 12 }}
      >
        <SourceStatusChip status={basicStatus} now={now} />
        <SourceStatusChip status={detailedStatus} now={now} />
      </div>

      <div className={`row cols-1-3 sleep-layout${params.date ? " showing-night" : ""}`}>
        <Panel
          className="sleep-list-panel"
          title="Nights"
          note={recordedNights > 0 ? `${recordedNights} stored` : undefined}
          footer={
            recordedNights > 0 && filesNeverSynced ? (
              <span>
                {filesIncluded
                  ? "Detailed nights come from the watch’s files area, which has not been synced."
                  : "Detailed nights come from the watch’s files area, which is not in your sync selection."}{" "}
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => openSync(["files"])}
                  disabled={syncBusy || uploadBusy}
                >
                  Sync files
                </button>
              </span>
            ) : undefined
          }
        >
          {nights.isPending ? (
            <LoadingRows rows={9} label="Loading the nights" />
          ) : nights.isError ? (
            <ErrorBlock message={errorMessage(nights.error)} onRetry={() => void nights.refetch()} />
          ) : recordedNights === 0 ? (
            filesNeverSynced ? (
              <EmptyState
                title={
                  filesIncluded
                    ? "No sleep records yet"
                    : "Detailed sleep is not in your sync selection"
                }
                action={
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => openSync(["files"])}
                    disabled={syncBusy || uploadBusy}
                  >
                    Sync files
                  </button>
                }
              >
                {filesIncluded
                  ? "The watch’s detailed nights, including score and stages, come from its files area (the TruSleep dictionary). Sync files to read them."
                  : "Your saved sync selection leaves out the files area, so the detailed nights from the TruSleep dictionary have never been read on this computer. Sync files reads them once, or add Files in the top bar’s Sync now."}
              </EmptyState>
            ) : filesUnsupported ? (
              <EmptyState title="Detailed sleep is not supported">
                This watch does not advertise its detailed sleep file. Basic sleep records can still
                appear when the watch has them.
              </EmptyState>
            ) : detailedUnrecognized ? (
              <EmptyState
                title="Detailed sleep format not recognized"
                action={
                  <Link className="btn btn-sm" to="/diagnostics">
                    Open Diagnostics
                  </Link>
                }
              >
                The watch’s detailed sleep file uses a format this app does not decode. No night is
                invented from it.
              </EmptyState>
            ) : detailedFailed ? (
              <EmptyState
                title="The detailed sleep read failed"
                action={
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => openSync(["sleep", "files"])}
                    disabled={syncBusy || uploadBusy}
                  >
                    Sync sleep
                  </button>
                }
              >
                The last read of the watch’s sleep files did not finish. Diagnostics names the
                source and its last successful read.
              </EmptyState>
            ) : detailedStale ? (
              <EmptyState
                title="Only older sleep records"
                action={
                  <Link className="btn btn-sm" to="/diagnostics">
                    Open Diagnostics
                  </Link>
                }
              >
                The watch returned detailed sleep for an older window only. Nothing from this
                window is shown as a night.
              </EmptyState>
            ) : detailedEmpty ? (
              <EmptyState
                title="No sleep in this window"
                action={
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => openSync(["sleep", "files"])}
                    disabled={syncBusy || uploadBusy}
                  >
                    Sync sleep
                  </button>
                }
              >
                The watch answered both sleep sources and reported no sleep periods for this window.
                That is not a zero-length night.
              </EmptyState>
            ) : (
              <EmptyState
                title="No nights recorded"
                action={
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => openSync()}
                    disabled={syncBusy || uploadBusy}
                  >
                    Sync the watch
                  </button>
                }
              >
                The watch has no sleep record for the last 30 nights.
              </EmptyState>
            )
          ) : (
            <div className="list night-list" aria-label="Nights">
              {nights.data.map((entry) => (
                <NightRow key={entry.date} night={entry} selected={entry.date === selected} />
              ))}
            </div>
          )}
        </Panel>

        <div className="stack sleep-detail-panel">
          {night.isPending && selected ? (
            <Panel title="Night">
              <LoadingBlock rows={3} />
              <div className="skeleton" style={{ height: 190, marginTop: 12 }} />
            </Panel>
          ) : night.isError && selected ? (
            <Panel title={`Sleep for ${formatDay(selected)}`}>
              <ErrorBlock
                title="This night was not in the file"
                message={errorMessage(night.error)}
                onRetry={() => void night.refetch()}
              />
              <div style={{ marginTop: 12 }}>
                {latest ? <PanelLink to={`/sleep/${latest}`}>Open the latest recorded night →</PanelLink> : null}
              </div>
            </Panel>
          ) : night.data ? (
            <NightDetail night={night.data} nights={nights.data ?? []} />
          ) : (
            <Panel title="Night">
              <EmptyState title="Choose a night">Pick a date on the left to see its stages and readings.</EmptyState>
            </Panel>
          )}
        </div>
      </div>
    </>
  );
}

function NightRow({ night, selected }: { night: SleepNight; selected: boolean }) {
  const today = isoDateOf(dataSource.now());
  const label =
    night.date === today
      ? "Last night"
      : night.date.slice(0, 4) === today.slice(0, 4)
        ? formatDay(night.date)
        : formatDate(night.date);
  return (
    <Link
      className="list-row link-row"
      to={`/sleep/${night.date}`}
      aria-current={selected ? "true" : undefined}
    >
      <div className="grow">
        <div className="list-title">{label}</div>
        <div className="list-sub night-meta">
          <span>
            {isoClock(night.bedTime)} → {isoClock(night.wakeTime)} · {formatMinutes(night.asleepMinutes)}
          </span>
          {night.source === "basic" ? (
            <Pill tone="neutral" title="Only bedtime and wake-up were recorded; no stages">
              Times only
            </Pill>
          ) : null}
        </div>
      </div>
      <span className="num" style={{ minWidth: 32, textAlign: "right", fontWeight: 500 }}>
        {night.score === null ? "—" : formatInt(night.score)}
      </span>
    </Link>
  );
}

function NightDetail({ night, nights }: { night: SleepNight; nights: SleepNight[] }) {
  const index = nights.findIndex((entry) => entry.date === night.date);
  const newer = index > 0 ? nights[index - 1] : null;
  const older = index >= 0 && index < nights.length - 1 ? nights[index + 1] : null;
  const awakeGaps = night.stages.length;

  return (
    <>
      <Panel
        title={formatDayLong(night.date)}
        note={
          night.source === "dictionary"
            ? "Sleep stages from the watch."
            : "Start and end times only; this night has no score."
        }
        actions={
          <div className="inline">
            <Link className="btn btn-sm mobile-only" to="/sleep">
              All nights
            </Link>
            {newer ? (
              <Link className="btn btn-sm" to={`/sleep/${newer.date}`}>
                Newer
              </Link>
            ) : null}
            {older ? (
              <Link className="btn btn-sm" to={`/sleep/${older.date}`}>
                Older
              </Link>
            ) : null}
          </div>
        }
      >
        <div className="stat-row">
          <Stat
            label="Score"
            area="sleep"
            value={night.score === null ? "—" : formatInt(night.score)}
            unit={night.score === null ? undefined : "/ 100"}
            sub={night.score === null ? "Not scored on this night" : undefined}
          />
          <Stat label="Asleep" area="sleep" value={formatMinutes(night.asleepMinutes)} />
          <Stat
            label="Efficiency"
            area="sleep"
            value={night.efficiency === null ? "—" : `${night.efficiency}%`}
            sub={night.efficiency === null ? "Not reported" : undefined}
          />
          <Stat label="Bedtime" area="sleep" value={isoClock(night.bedTime)} />
          <Stat label="Wake-up" area="sleep" value={isoClock(night.wakeTime)} />
          <Stat label="Awake" area="sleep" value={formatMinutes(night.awakeMinutes)} />
        </div>
        <div style={{ marginTop: 16 }}>
          <Hypnogram night={night} />
        </div>
        <div className="notice" style={{ marginTop: 14 }}>
          <div>
            {night.source === "dictionary" ? (
              <>
                <strong>Stages come from the watch&rsquo;s detailed sleep file.</strong> The labels are
                documented names for the file&rsquo;s stage numbers: light, REM, deep, awake and nap.
              </>
            ) : (
              <>
                <strong>This night has no detailed stage file.</strong> Only light and deep spans were
                recorded; gaps between them are awake time the watch does not label.
              </>
            )}
          </div>
        </div>
      </Panel>

      <div className="row cols-1-1">
        <Panel title="Readings" note={`${awakeGaps} stage runs in this night`}>
          <dl className="kv">
            <div className="kv-row">
              <dt>Resting heart rate</dt>
              <dd>{night.restingHr ? `${night.restingHr.avg} bpm` : "—"}</dd>
            </div>
            <div className="kv-row">
              <dt>Heart rate range</dt>
              <dd>{night.restingHr ? `${night.restingHr.min}–${night.restingHr.max} bpm` : "—"}</dd>
            </div>
            <div className="kv-row">
              <dt>Blood oxygen</dt>
              <dd>{night.spo2 ? `${night.spo2.avg}% avg · ${night.spo2.min}% min` : "—"}</dd>
            </div>
            <div className="kv-row">
              <dt>Breathing rate</dt>
              <dd>{night.breathRate === null ? "—" : `${night.breathRate} /min`}</dd>
            </div>
            <div className="kv-row">
              <dt>HRV</dt>
              <dd>{night.hrv === null ? "—" : `${night.hrv} ms`}</dd>
            </div>
            <div className="kv-row">
              <dt>Sleep latency</dt>
              <dd>{formatDuration(night.latencyMinutes * 60)}</dd>
            </div>
          </dl>
        </Panel>

        <Panel title="How this night was read" note={night.source === "dictionary" ? "Full record" : "Times only"}>
          <ul className="stack-sm" style={{ margin: 0, paddingLeft: 18 }}>
            {night.notes.map((note) => (
              <li key={note} className="note-text">
                {note}
              </li>
            ))}
            <li className="note-text">
              {night.source === "dictionary"
                ? "The bedtime is the one the watch stored with the night."
                : "This night's record has only a start and a length, so there is no score or efficiency."}
            </li>
          </ul>
          <div style={{ marginTop: 12 }}>
            <PanelLink to="/trends">Sleep score trend →</PanelLink>
          </div>
        </Panel>
      </div>
    </>
  );
}

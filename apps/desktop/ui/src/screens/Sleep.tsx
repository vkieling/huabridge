/**
 * Sleep: the night list on the left, the selected night on the right.
 *
 * The hypnogram keeps the firmware's raw stage codes, naming only the two codes Gadgetbridge
 * documents (6 light, 7 deep). Each night says which source answered — the dictionary file or the
 * basic 07/0D periods — because the two do not carry the same fields.
 */

import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import {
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
import { Hypnogram } from "../components/charts/Hypnogram";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  PanelLink,
  Stat,
} from "../components/ui";

export default function Sleep() {
  const params = useParams();
  const { openSync } = useAppActions();
  const nights = useQuery({ queryKey: keys.nights(30), queryFn: () => dataSource.sleepNights(30) });
  const latest = nights.data?.[0]?.date;
  const selected = params.date ?? latest;

  const night = useQuery({
    queryKey: keys.night(selected ?? "none"),
    queryFn: () => dataSource.sleepNight(selected as string),
    enabled: selected !== undefined,
  });

  const recordedNights = nights.data?.length ?? 0;

  return (
    <>
      <PageHeader
        title="Sleep"
        subtitle={
          recordedNights > 0
            ? `The last 30 nights · ${recordedNights} recorded · ${nights.data?.filter((entry) => entry.score === null).length ?? 0} with basic periods only.`
            : "The last 30 nights from the dictionary file and the basic 07/0D periods."
        }
        freshness={<span className="freshness">Score and stages arrive with each sync</span>}
      />

      <div className={`row cols-1-3 sleep-layout${params.date ? " showing-night" : ""}`}>
        <Panel className="sleep-list-panel" title="Nights" note={recordedNights > 0 ? `${recordedNights} in the window` : undefined}>
          {nights.isPending ? (
            <LoadingRows rows={9} label="Loading the nights" />
          ) : nights.isError ? (
            <ErrorBlock message={errorMessage(nights.error)} onRetry={() => void nights.refetch()} />
          ) : recordedNights === 0 ? (
            <EmptyState
              title="No nights recorded"
              action={
                <button type="button" className="btn btn-sm" onClick={() => openSync()}>
                  Sync the watch
                </button>
              }
            >
              Neither the dictionary file nor 07/0D has a night for the last 30 days.
            </EmptyState>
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
  const label = night.date === today ? "Last night" : formatDay(night.date);
  return (
    <Link
      className="list-row link-row"
      to={`/sleep/${night.date}`}
      aria-current={selected ? "true" : undefined}
    >
      <div className="grow">
        <div className="list-title">{label}</div>
        <div className="list-sub">
          {isoClock(night.bedTime)} → {isoClock(night.wakeTime)} · {formatMinutes(night.asleepMinutes)}
          {night.source === "basic" ? " · basic" : ""}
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
            ? "Dictionary sleep file 700013, stages expanded from the detail records."
            : "Basic 07/0D periods; no score, efficiency or stage dictionary."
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
            value={night.score === null ? "—" : formatInt(night.score)}
            unit={night.score === null ? undefined : "/ 100"}
            sub={night.score === null ? "Not in the basic periods" : undefined}
          />
          <Stat label="Asleep" value={formatMinutes(night.asleepMinutes)} />
          <Stat
            label="Efficiency"
            value={night.efficiency === null ? "—" : `${night.efficiency}%`}
            sub={night.efficiency === null ? "Not reported" : undefined}
          />
          <Stat label="Bedtime" value={isoClock(night.bedTime)} />
          <Stat label="Wake-up" value={isoClock(night.wakeTime)} />
          <Stat label="Awake" value={formatMinutes(night.awakeMinutes)} />
        </div>
        <div style={{ marginTop: 16 }}>
          <Hypnogram night={night} />
        </div>
        <div className="notice" style={{ marginTop: 14 }}>
          <div>
            <strong>Stage codes stay raw where the firmware does not name them.</strong>{" "}
            Gadgetbridge maps 6 to light and 7 to deep; this unit reports 1, 2 and 3 for TruSleep, so those
            rows keep the code. Gaps between runs are awake time the firmware does not label.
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

        <Panel title="Where it came from" note={night.source === "dictionary" ? "Dictionary file" : "07/0D basic periods"}>
          <ul className="stack-sm" style={{ margin: 0, paddingLeft: 18 }}>
            {night.notes.map((note) => (
              <li key={note} className="note-text">
                {note}
              </li>
            ))}
            <li className="note-text">
              {night.source === "dictionary"
                ? "Bed time comes from 700013298 when expanded capability 199 is set and the night's validData is not −1."
                : "Basic periods carry a start and a length only; the score and efficiency fields do not exist on this path."}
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

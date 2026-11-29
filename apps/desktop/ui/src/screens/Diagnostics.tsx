/**
 * Diagnostics: the redacted trace stream.
 *
 * What is printed is exactly what `huabridge_proto::trace` allows: direction, time, service and
 * command, the length on the wire, TLV tags and JSON key names. Values, addresses, account ids and
 * keys never reach this screen, and the note says so without decoration.
 */

import { useQuery } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";

import { dataSource, errorMessage } from "../data";
import { formatDate, formatInt, formatRelative, isoClock, isoDateOf, shortCommand } from "../data/format";
import type { SourceStatus, TraceDirection, TraceEvent } from "../data/types";
import { keys } from "../lib/keys";
import { sourceStateLabel, sourceStateTone, sourceStatusReason } from "../lib/source-status";
import { traceTone } from "../lib/trace-level";
import {
  EmptyState,
  ErrorBlock,
  LoadingRows,
  PageHeader,
  Panel,
  Pill,
  Segmented,
} from "../components/ui";

type DirectionFilter = "all" | TraceDirection;

const DIRECTION_OPTIONS: { value: DirectionFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "out", label: "Out" },
  { value: "in", label: "In" },
  { value: "event", label: "Events" },
];

const DIRECTION_LABEL: Record<TraceDirection, string> = {
  out: "→ out",
  in: "← in",
  event: "event",
};

export default function Diagnostics() {
  const initial = useQuery({ queryKey: keys.trace, queryFn: () => dataSource.traceEvents(0) });
  const sources = useQuery({ queryKey: keys.sourceStatus, queryFn: () => dataSource.sourceStatus() });
  const now = dataSource.now();
  const [live, setLive] = useState<TraceEvent[]>([]);
  const [direction, setDirection] = useState<DirectionFilter>("all");
  const [area, setArea] = useState<string>("all");
  const [paused, setPaused] = useState(false);
  const [expanded, setExpanded] = useState<number | null>(null);

  useEffect(() => {
    if (paused || !initial.data) return;
    return dataSource.onTraceEvent((event) => {
      setLive((previous) => {
        if (previous.some((entry) => entry.seq === event.seq)) return previous;
        return [...previous, event].slice(-500);
      });
    });
  }, [paused, initial.data]);

  const events = useMemo(() => {
    const known = new Set((initial.data ?? []).map((event) => event.seq));
    const merged = [...(initial.data ?? []), ...live.filter((event) => !known.has(event.seq))];
    return merged.sort((a, b) => a.seq - b.seq).slice(-500);
  }, [initial.data, live]);

  const areas = useMemo(() => {
    const unique = new Set(events.map((event) => event.area));
    return ["all", ...[...unique].sort()];
  }, [events]);

  const visible = events.filter(
    (event) => (direction === "all" || event.direction === direction) && (area === "all" || event.area === area),
  );

  const lastSeq = events.at(-1)?.seq ?? 0;

  async function resume() {
    setPaused(false);
    try {
      const missed = await dataSource.traceEvents(lastSeq);
      setLive((previous) => {
        const known = new Set([...(initial.data ?? []), ...previous].map((event) => event.seq));
        return [...previous, ...missed.filter((event) => !known.has(event.seq))].slice(-500);
      });
    } catch {
      // The subscription below carries on; a missed catch-up is not worth an error banner.
    }
  }

  return (
    <>
      <PageHeader
        title="Diagnostics"
        subtitle={
          <>
            Session open · events keep the order they arrived in. The trace prints tags, lengths and JSON key names
            only — no values, addresses, account ids or keys.
          </>
        }
        actions={
          <div className="inline">
            <Pill tone={paused ? "warning" : "positive"} title={paused ? "The stream is paused" : "Events arrive live"}>
              {paused ? "Paused" : "Live"}
            </Pill>
            <button type="button" className="btn btn-sm" onClick={() => (paused ? void resume() : setPaused(true))}>
              {paused ? "Resume stream" : "Pause stream"}
            </button>
          </div>
        }
      />

      <Panel
        title="Data sources"
        note="What each sleep and stress source last returned, and when it last succeeded."
        className="section"
      >
        {sources.isPending ? (
          <LoadingRows rows={3} label="Loading source status" />
        ) : sources.isError ? (
          <ErrorBlock
            title="The source status could not be read"
            message={errorMessage(sources.error)}
            onRetry={() => void sources.refetch()}
          />
        ) : (
          <div className="list" aria-label="Data source status">
            {sources.data.map((status) => (
              <SourceRow key={status.source} status={status} now={now} />
            ))}
          </div>
        )}
      </Panel>

      <div className="trace-toolbar">
        <Segmented label="Direction" value={direction} options={DIRECTION_OPTIONS} onChange={setDirection} />
        <label className="small muted" htmlFor="trace-area">
          Area
        </label>
        <select id="trace-area" className="input" value={area} onChange={(event) => setArea(event.target.value)} style={{ height: 32 }}>
          {areas.map((entry) => (
            <option key={entry} value={entry}>
              {entry === "all" ? "All areas" : entry}
            </option>
          ))}
        </select>
        <span className="small muted" style={{ marginLeft: "auto" }}>
          {visible.length} of {events.length} events · newest at the bottom
        </span>
      </div>

      <Panel
        title="Trace"
        note={paused ? "Stream paused; events stay on screen." : "New events append every few seconds."}
        footer={
          <>
            <span>
              HUABRIDGE_TRACE=1 shows the same fields in the CLI. Run a sync to see a full area.
            </span>
            <Link className="panel-link" to="/connect">
              Connect and trace →
            </Link>
          </>
        }
      >
        {initial.isPending ? (
          <LoadingRows rows={9} label="Loading trace events" />
        ) : initial.isError ? (
          <ErrorBlock
            title="The trace could not be read"
            message={errorMessage(initial.error)}
            onRetry={() => void initial.refetch()}
          />
        ) : events.length === 0 ? (
          <EmptyState title="No trace events yet" action={<Link className="btn btn-sm" to="/connect">Connect the watch</Link>}>
            A session prints its first events when it opens; a sync then adds one line per request and reply.
          </EmptyState>
        ) : visible.length === 0 ? (
          <EmptyState
            title="No event matches the filter"
            action={
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  setDirection("all");
                  setArea("all");
                }}
              >
                Clear filters
              </button>
            }
          >
            {events.length} events are on screen in other directions or areas.
          </EmptyState>
        ) : (
          <div className="trace-list" aria-label="Trace events">
            <div className="trace-head" aria-hidden>
              <span>Time</span>
              <span>Direction</span>
              <span>Service</span>
              <span>Event</span>
              <span style={{ textAlign: "right" }}>Length</span>
            </div>
            {visible.map((event) => (
              <TraceRow
                key={event.seq}
                event={event}
                expanded={expanded === event.seq}
                onToggle={() => setExpanded(expanded === event.seq ? null : event.seq)}
              />
            ))}
          </div>
        )}
      </Panel>
    </>
  );
}

function SourceRow({ status, now }: { status: SourceStatus; now: string }) {
  const lastSuccess = status.lastSuccessAt;
  const successLine = lastSuccess
    ? `${formatDate(isoDateOf(lastSuccess))} ${isoClock(lastSuccess)} (${formatRelative(lastSuccess, now)})`
    : "never";
  // The origin and window belong to the successful read, not to a later stale or failed attempt.
  const origin = lastSuccess ? status.lastSuccessOrigin : null;
  const windowSince = lastSuccess ? status.lastSuccessWindowSince : null;
  const windowUntil = lastSuccess ? status.lastSuccessWindowUntil : null;
  const window =
    windowSince && windowUntil
      ? `${formatDate(isoDateOf(windowSince))} – ${formatDate(isoDateOf(windowUntil))}`
      : null;
  const explanation = status.detail ?? sourceStatusReason(status, now);
  return (
    <div className="list-row">
      <div className="grow">
        <div className="list-title">
          {status.label} <span className="small muted">· {status.source}</span>
        </div>
        <div className="list-sub">
          Last successful read: {successLine}
          {origin ? ` · ${origin}` : ""}
          {window ? ` · window ${window}` : ""}
        </div>
        <div className="list-sub">{explanation}</div>
      </div>
      <Pill tone={sourceStateTone(status.state)} title={sourceStatusReason(status, now)}>
        {sourceStateLabel(status.state)}
      </Pill>
    </div>
  );
}

function TraceRow({
  event,
  expanded,
  onToggle,
}: {
  event: TraceEvent;
  expanded: boolean;
  onToggle: () => void;
}) {
  const code =
    event.service !== null
      ? `${shortCommand(event.service)}/${shortCommand(event.command)}`
      : event.area;
  return (
    <button
      type="button"
      className="trace-row"
      data-trace-tone={traceTone(event)}
      aria-expanded={expanded}
      onClick={onToggle}
      aria-label={`${DIRECTION_LABEL[event.direction]} at ${isoClock(event.at)}: ${event.label}. ${expanded ? "Collapse" : "Expand"} details`}
    >
      <span className="trace-time">{isoClock(event.at)}</span>
      <span className="trace-direction" data-direction={event.direction}>
        {DIRECTION_LABEL[event.direction]}
      </span>
      <span className="trace-code">{code}</span>
      <span className="trace-label">{event.label}</span>
      <span className="trace-length">{event.length === null ? "—" : `${formatInt(event.length)} B`}</span>
      {expanded ? (
        <span className="trace-detail">
          <span>
            Area <strong>{event.area}</strong> · sequence {event.seq} ·{" "}
            {event.length === null ? "no bytes on the wire" : `${formatInt(event.length)} bytes`} ·{" "}
            {event.direction === "event" ? "local event" : "already redacted"}
          </span>
          <span className="tag-row">
            <span>TLV tags</span>
            {event.tags.length === 0 ? (
              <span>none</span>
            ) : (
              event.tags.map((tag) => (
                <span className="tag" key={tag}>
                  {tag}
                </span>
              ))
            )}
          </span>
          <span className="tag-row">
            <span>JSON keys</span>
            {event.keys.length === 0 ? (
              <span>none</span>
            ) : (
              event.keys.map((key) => (
                <span className="tag" key={key}>
                  {key}
                </span>
              ))
            )}
          </span>
          <span>
            Values are never printed. A request with no length is a local step, such as the RFCOMM channel opening;
            the byte count is what crossed the link.
          </span>
        </span>
      ) : null}
    </button>
  );
}

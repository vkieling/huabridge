/**
 * Device: is the watch healthy, and what can this firmware actually do?
 *
 * The capability matrix is the biggest block because it is the question the screen exists for:
 * which areas answered, which are absent by firmware, and which still need a real read to be sure.
 */

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router-dom";

import { dataSource, errorMessage } from "../data";
import { formatDuration, formatInt, formatRelative, isoClock } from "../data/format";
import type { CapabilityRow, CapabilityStatus, SyncRun } from "../data/types";
import { keys } from "../lib/keys";
import {
  EmptyState,
  EmptyTable,
  ErrorBlock,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  Pill,
  Segmented,
} from "../components/ui";

type CapabilityFilter = "all" | CapabilityStatus;

const FILTERS: { value: CapabilityFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "supported", label: "Supported" },
  { value: "not-verified", label: "Not verified" },
  { value: "not-supported", label: "Not supported" },
];

const STATUS_LABEL: Record<CapabilityStatus, string> = {
  supported: "Supported",
  "not-verified": "Not verified",
  "not-supported": "Not supported",
};

const STATUS_TONE = {
  supported: "positive",
  "not-verified": "warning",
  "not-supported": "neutral",
} as const;

export default function Device() {
  const now = dataSource.now();
  const [filter, setFilter] = useState<CapabilityFilter>("all");
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });
  const capabilities = useQuery({ queryKey: keys.capabilities, queryFn: () => dataSource.capabilities() });
  const syncLog = useQuery({ queryKey: keys.syncLog(8), queryFn: () => dataSource.syncLog(8) });
  const connection = useQuery({ queryKey: keys.connection, queryFn: () => dataSource.connection() });

  const rows = capabilities.data?.rows ?? [];
  const visible = rows.filter((row) => filter === "all" || row.status === filter);
  const counts = {
    all: rows.length,
    supported: rows.filter((row) => row.status === "supported").length,
    "not-verified": rows.filter((row) => row.status === "not-verified").length,
    "not-supported": rows.filter((row) => row.status === "not-supported").length,
  };

  if (device.isPending) {
    return (
      <>
        <PageHeader title="Device" subtitle="Reading the product info, battery and capability map." />
        <div className="row cols-2-1">
          <Panel title="Link">
            <LoadingBlock rows={3} />
          </Panel>
          <Panel title="Identity">
            <LoadingBlock rows={4} />
          </Panel>
        </div>
        <div className="section">
          <Panel title="Capabilities">
            <LoadingRows rows={7} />
          </Panel>
        </div>
      </>
    );
  }

  if (device.isError) {
    return (
      <>
        <PageHeader title="Device" subtitle="The watch did not answer." />
        <ErrorBlock message={errorMessage(device.error)} onRetry={() => void device.refetch()} />
        <div className="section row cols-2-1">
          <Panel title="What to try">
            <div className="note-text">
              <p>
                01/07 and 01/08 must be sent encrypted on this firmware; a plaintext request returns 100010. If the
                session failed before that, reconnect first.
              </p>
              <p style={{ marginTop: 8 }}>
                <Link className="link" to="/connect">
                  Connect a watch
                </Link>{" "}
                ·{" "}
                <Link className="link" to="/diagnostics">
                  Open diagnostics
                </Link>
              </p>
            </div>
          </Panel>
          <Panel title="What this screen needs" note="Service 0x01">
            <dl className="kv">
              <div className="kv-row">
                <dt>Product info</dt>
                <dd>01/07, encrypted</dd>
              </div>
              <div className="kv-row">
                <dt>Battery</dt>
                <dd>01/08, encrypted</dd>
              </div>
              <div className="kv-row">
                <dt>Capabilities</dt>
                <dd>01/02, 01/03, 01/37</dd>
              </div>
            </dl>
          </Panel>
        </div>
      </>
    );
  }

  const data = device.data;
  const link = connection.data;
  const battery = data.batteryPercent;

  return (
    <>
      <PageHeader
        title="Device"
        subtitle={
          <>
            {data.productModel} · firmware {data.firmware} · {data.serviceCount} services advertised ·{" "}
            {data.wearStatus.toLowerCase()}
          </>
        }
        freshness={<span className="freshness">Read {formatRelative(data.readAt, now)}</span>}
        actions={<Link className="btn" to="/connect">Connect a watch</Link>}
      />

      <div className="row cols-2-1">
        <Panel title="Link" note={link?.detail ?? "No session open"} actions={<StatusPill phase={link?.phase} />}>
          <div className="stack-sm">
            <div className="stat-row">
              <div className="stat">
                <div className="stat-label">Since</div>
                <div className="stat-value" style={{ fontSize: 18 }}>
                  {link ? `${isoClock(link.since)}` : "—"}
                </div>
                <div className="stat-sub">{link ? formatRelative(link.since, now) : "No session"}</div>
              </div>
              <div className="stat">
                <div className="stat-label">Battery</div>
                <div className="stat-value">
                  {battery === null ? "—" : battery}
                  {battery !== null ? <span className="unit">%</span> : null}
                </div>
                <div className="stat-sub">{data.charging ? "Charging" : "On battery"}</div>
              </div>
              <div className="stat">
                <div className="stat-label">Last sync</div>
                <div className="stat-value" style={{ fontSize: 18 }}>
                  {syncLog.data?.[0] ? isoClock(syncLog.data[0].finishedAt) : "—"}
                </div>
                <div className="stat-sub">
                  {syncLog.data?.[0] ? formatRelative(syncLog.data[0].finishedAt, now) : "Never"}
                </div>
              </div>
            </div>
            <div>
              <div className="small muted" style={{ marginBottom: 4 }}>
                Battery level, 0–100
              </div>
              <div className="progress-track" role="img" aria-label={battery === null ? "Battery level unknown" : `Battery at ${battery} percent`}>
                <div className="progress-fill" style={{ width: `${battery ?? 0}%` }} />
              </div>
              <div className="spread small muted" style={{ marginTop: 4 }}>
                <span>0</span>
                <span>100</span>
              </div>
            </div>
            <p className="note-text">
              The link is read over the main RFCOMM channel. A pair or a sync asks the watch for confirmation; the
              reads themselves never change a setting.
            </p>
          </div>
        </Panel>

        <Panel title="Identity" note="01/07 product info">
          <dl className="kv">
            <div className="kv-row">
              <dt>Model</dt>
              <dd>{data.productModel}</dd>
            </div>
            <div className="kv-row">
              <dt>Firmware</dt>
              <dd>{data.firmware}</dd>
            </div>
            <div className="kv-row">
              <dt>Hardware</dt>
              <dd>{data.hardware}</dd>
            </div>
            <div className="kv-row">
              <dt>Region</dt>
              <dd>{data.region}</dd>
            </div>
            <div className="kv-row">
              <dt>Package</dt>
              <dd>{data.packageName}</dd>
            </div>
            <div className="kv-row">
              <dt>Serial</dt>
              <dd className="mono">{data.serialMasked}</dd>
            </div>
          </dl>
        </Panel>
      </div>

      <div className="section">
        <Panel
          title="Capabilities"
          note={
            capabilities.data
              ? `${counts.supported} supported · ${counts["not-verified"]} not verified · ${counts["not-supported"]} not supported`
              : "Reading 01/02, 01/03 and 01/37."
          }
          actions={<Segmented label="Capability status" value={filter} options={FILTERS} onChange={setFilter} />}
        >
          {capabilities.isPending ? (
            <LoadingRows rows={8} label="Loading capabilities" />
          ) : capabilities.isError ? (
            <ErrorBlock message={errorMessage(capabilities.error)} onRetry={() => void capabilities.refetch()} />
          ) : rows.length === 0 ? (
            <EmptyState
              title="No capability map"
              action={<Link className="btn btn-sm" to="/connect">Connect the watch</Link>}
            >
              The three capability requests are the first thing a session sends. Without them no reader knows which
              gates apply.
            </EmptyState>
          ) : (
            <>
            <div className="capability-cards">
              {visible.map((row) => (
                <div className="capability-card" key={row.id}>
                  <div className="spread">
                    <span className="list-title">{row.label}</span>
                    <Pill tone={STATUS_TONE[row.status]}>{STATUS_LABEL[row.status]}</Pill>
                  </div>
                  <div className="list-sub mono">{row.gate}</div>
                  <div className="note-text">{row.note}</div>
                </div>
              ))}
            </div>
            <div className="table-wrap capability-table">
              <table className="table">
                <caption className="sr-only">Capability matrix, filtered by status</caption>
                <thead>
                  <tr>
                    <th scope="col">Area</th>
                    <th scope="col">Gate</th>
                    <th scope="col">Status</th>
                    <th scope="col" className="grow">What it means</th>
                  </tr>
                </thead>
                <tbody>
                  {visible.map((row) => (
                    <CapabilityTableRow key={row.id} row={row} />
                  ))}
                  {visible.length === 0 ? (
                    <EmptyTable colSpan={4}>
                      No area is in that state. Switch back to All to see the other {rows.length - 0} rows.
                    </EmptyTable>
                  ) : null}
                </tbody>
              </table>
            </div>
            </>
          )}
          <div className="table-foot">
            <span>Not verified means the watch advertises it but no read has returned data yet.</span>
            <span>{capabilities.data ? `${capabilities.data.services.length} services shown below` : ""}</span>
          </div>
        </Panel>
      </div>

      <div className="section row cols-2-1">
        <Panel title="Sync log" note="The last 8 sessions, newest first." footer={<Link className="panel-link" to="/diagnostics">Open the trace →</Link>}>
          {syncLog.isPending ? (
            <LoadingRows rows={6} label="Loading the sync log" />
          ) : syncLog.isError ? (
            <ErrorBlock message={errorMessage(syncLog.error)} onRetry={() => void syncLog.refetch()} />
          ) : !syncLog.data || syncLog.data.length === 0 ? (
            <EmptyState title="No syncs yet">A sync writes one row per area; the first one appears here.</EmptyState>
          ) : (
            <>
            <div className="sync-cards">
              {syncLog.data.map((run) => {
                const failed = run.areas.filter((area) => area.state === "failed");
                return (
                  <div className="sync-card" key={run.id}>
                    <div className="spread">
                      <span className="list-title">
                        {isoClock(run.startedAt)} · {run.trigger}
                      </span>
                      <Pill tone={run.ok ? "positive" : "negative"}>{run.ok ? "Complete" : `${failed.length} failed`}</Pill>
                    </div>
                    <div className="list-sub">
                      {formatInt(run.records)} records · {formatDuration(run.durationMs / 1000)} ·{" "}
                      {formatRelative(run.startedAt, dataSource.now())}
                    </div>
                    {failed.length > 0 ? (
                      <div className="list-sub">{failed.map((area) => `${area.label}: ${area.message ?? "failed"}`).join(" · ")}</div>
                    ) : null}
                  </div>
                );
              })}
            </div>
            <div className="table-wrap sync-table">
              <table className="table">
                <caption className="sr-only">Recent sync sessions</caption>
                <thead>
                  <tr>
                    <th scope="col">Started</th>
                    <th scope="col">Trigger</th>
                    <th scope="col" className="num">Records</th>
                    <th scope="col" className="num">Time</th>
                    <th scope="col">Outcome</th>
                  </tr>
                </thead>
                <tbody>
                  {syncLog.data.map((run) => (
                    <SyncRow key={run.id} run={run} />
                  ))}
                </tbody>
              </table>
            </div>
            </>
          )}
        </Panel>

        <Panel title="Expanded capabilities" note="01/37 bitfield">
          {capabilities.data ? (
            <dl className="kv">
              {capabilities.data.expandedBits.map((bit) => (
                <div className="kv-row" key={bit.bit}>
                  <dt>
                    {bit.name} <span className="mono">bit {bit.bit}</span>
                  </dt>
                  <dd>
                    <Pill tone={bit.set ? "positive" : "neutral"}>{bit.set ? "Set" : "Clear"}</Pill>
                  </dd>
                </div>
              ))}
            </dl>
          ) : (
            <LoadingBlock rows={5} />
          )}
          <p className="note-text" style={{ marginTop: 12 }}>
            A clear bit is the authority: the reader skips that area instead of sending a request the watch would
            reject.
          </p>
        </Panel>
      </div>

      <div className="section">
        <Panel title="Advertised services" note="01/02, in the capability table's fixed order">
          {capabilities.data ? (
            <div className="inline" style={{ gap: 8 }}>
              {capabilities.data.services.map((service) => (
                <span key={service.id} className="pill pill-outline">
                  <span className="mono">{service.id}</span> {service.name} · {service.commands}
                </span>
              ))}
            </div>
          ) : (
            <LoadingBlock rows={2} />
          )}
        </Panel>
      </div>
    </>
  );
}

function StatusPill({ phase }: { phase?: string }) {
  if (!phase) return <Pill tone="neutral">Unknown</Pill>;
  const tone = phase === "connected" ? "positive" : phase === "failed" ? "negative" : "neutral";
  return <Pill tone={tone}>{phase.charAt(0).toUpperCase() + phase.slice(1)}</Pill>;
}

function CapabilityTableRow({ row }: { row: CapabilityRow }) {
  return (
    <tr>
      <td className="identity">{row.label}</td>
      <td className="mono">{row.gate}</td>
      <td>
        <Pill tone={STATUS_TONE[row.status]}>{STATUS_LABEL[row.status]}</Pill>
      </td>
      <td className="grow muted" style={{ whiteSpace: "normal" }}>
        {row.note}
      </td>
    </tr>
  );
}

function SyncRow({ run }: { run: SyncRun }) {
  const failed = run.areas.filter((area) => area.state === "failed");
  const skipped = run.areas.filter((area) => area.state === "skipped");
  return (
    <tr className={failed.length > 0 ? "failed" : undefined}>
      <td>
        {isoClock(run.startedAt)}
        <div className="sub">{formatRelative(run.startedAt, dataSource.now())}</div>
      </td>
      <td>{run.trigger}</td>
      <td className="num">{formatInt(run.records)}</td>
      <td className="num">{formatDuration(run.durationMs / 1000)}</td>
      <td style={{ whiteSpace: "normal" }}>
        <Pill tone={run.ok ? "positive" : "negative"}>{run.ok ? "Complete" : `${failed.length} failed`}</Pill>
        {failed.length > 0 ? (
          <div className="sub">
            {failed.map((area) => `${area.label}: ${area.message ?? "failed"}`).join(" · ")}
          </div>
        ) : skipped.length > 0 ? (
          <div className="sub">{skipped.map((area) => `${area.label} skipped`).join(" · ")}</div>
        ) : run.note ? (
          <div className="sub">{run.note}</div>
        ) : null}
      </td>
    </tr>
  );
}

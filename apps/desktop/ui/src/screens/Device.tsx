/**
 * Device: is the watch healthy, and what can this firmware actually do?
 *
 * The capability matrix is the biggest block because it is the question the screen exists for:
 * which areas answered, which are absent by firmware, and which still need a real read to be sure.
 */

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage, isNotReadError } from "../data";
import { formatDuration, formatInt, formatRelative, isoClock } from "../data/format";
import type {
  CapabilityRow,
  CapabilityStatus,
  DeviceModel,
  DeviceSupport,
  PairingStatus,
  SyncRun,
} from "../data/types";
import { batteryTone } from "../lib/connection";
import { keys } from "../lib/keys";
import { modelSupport } from "../lib/model-support";
import { watchFriendlyName } from "../lib/watch-art";
import { selectionIncludes, useSyncSelection } from "../lib/sync-selection";
import { syncRunSummary, UNREACHABLE_SYNC_NOTE } from "../lib/sync-status";
import { IconBattery, IconClock, IconRefresh } from "../components/icons";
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
  Stat,
} from "../components/ui";

type CapabilityFilter = "all" | CapabilityStatus;

const FILTERS: { value: CapabilityFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "supported", label: "Supported" },
  { value: "not-verified", label: "Not verified" },
  { value: "not-supported", label: "Not supported" },
];

/** The sessions the Sync log panel reads and how many it shows before "Show all". */
const SYNC_LOG_LIMIT = 20;
export const SYNC_PREVIEW_COUNT = 5;

/** The support tier as the Device screen spells it. */
function supportLabel(model: DeviceModel | null | undefined): string {
  switch (modelSupport(model)) {
    case "verified":
      return "Verified";
    case "experimental":
      return "Experimental";
    case "unverified":
      return "Unverified";
  }
}

/** The support tier's pill stays semantic: it agrees with the model notice under the title. */
const SUPPORT_TONE: Record<DeviceSupport, "positive" | "warning" | "neutral"> = {
  verified: "positive",
  experimental: "warning",
  unverified: "neutral",
};

/** The saved pairing state in the Link panel's words; not the macOS Bluetooth pairing. */
function pairingLabel(status: PairingStatus | undefined): string {
  switch (status) {
    case "paired":
      return "Saved pairing";
    case "attention":
      return "Needs re-pairing";
    case "pending":
      return "Incomplete";
    case "unpaired":
      return "Not paired";
    default:
      return "—";
  }
}

/** A registry id rendered as words, e.g. `watch-fit-4-pro` becomes "Watch Fit 4 Pro". */
function modelLabelFromId(id: string): string {
  return id
    .split("-")
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(" ");
}

/** The model shown in a quirk-inheritance note, or null when the quirks are its own. */
function inheritedQuirksFrom(model: DeviceModel | null | undefined): string | null {
  const from = model?.quirksInheritedFrom;
  return from ? modelLabelFromId(from) : null;
}

/** The Device capability note, driven by the model's transaction-envelope behaviour. */
export function deviceReadNote(model: DeviceModel | null | undefined): string {
  if (!model) {
    return "Device reads follow the model's transaction envelope.";
  }
  if (!model.transactionsEncrypted) {
    return "Device reads are sent plaintext, like this model's other transactions.";
  }
  return "01/07 and 01/08 are sealed in the transaction envelope.";
}

/** The sessions the panel shows: the newest five, or every read session after "Show all". */
export function previewSyncRuns(runs: SyncRun[], showAll: boolean): SyncRun[] {
  return showAll ? runs : runs.slice(0, SYNC_PREVIEW_COUNT);
}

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

/** A sync result's tone as the pill spells it. */
const PILL_TONE = {
  idle: "neutral",
  busy: "accent",
  ok: "positive",
  warning: "warning",
  error: "negative",
} as const;

export default function Device() {
  const now = dataSource.now();
  const { openSync, syncBusy, uploadBusy } = useAppActions();
  const [filter, setFilter] = useState<CapabilityFilter>("all");
  const [showAllSyncs, setShowAllSyncs] = useState(false);
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });
  const capabilities = useQuery({ queryKey: keys.capabilities, queryFn: () => dataSource.capabilities() });
  const syncLog = useQuery({
    queryKey: keys.syncLog(SYNC_LOG_LIMIT),
    queryFn: () => dataSource.syncLog(SYNC_LOG_LIMIT),
  });
  const connection = useQuery({ queryKey: keys.connection, queryFn: () => dataSource.connection() });

  const model = connection.data?.model;
  const quirkSource = inheritedQuirksFrom(model);
  // The capability note comes from the profile's quirk. An experimental row inherits the quirk
  // from a verified model, so the note names it.
  const rows = (capabilities.data?.rows ?? []).map((row) =>
    row.id === "device" ? { ...row, note: deviceReadNote(model) } : row,
  );
  const visible = rows.filter((row) => filter === "all" || row.status === filter);
  const counts = {
    all: rows.length,
    supported: rows.filter((row) => row.status === "supported").length,
    "not-verified": rows.filter((row) => row.status === "not-verified").length,
    "not-supported": rows.filter((row) => row.status === "not-supported").length,
  };
  // `CommandError::NotRead` is not a failure: the watch was never asked.
  const capabilitiesNotRead = capabilities.isError && isNotReadError(capabilities.error);
  const syncRuns = syncLog.data ?? [];
  const previewed = previewSyncRuns(syncRuns, showAllSyncs);
  const syncNote =
    syncRuns.length === 0
      ? "Newest first."
      : showAllSyncs
        ? `All ${formatInt(syncRuns.length)} sessions, newest first.`
        : syncRuns.length > SYNC_PREVIEW_COUNT
          ? `The latest ${SYNC_PREVIEW_COUNT} sessions, newest first.`
          : "The most recent sessions, newest first.";
  const syncAction = (
    <button type="button" className="btn btn-sm" onClick={() => openSync(["device"])} disabled={syncBusy || uploadBusy}>
      Sync the device area
    </button>
  );
  // Capabilities and services ride on the device connection. If the saved selection leaves Device
  // out, the empty state must not promise that the top bar's Sync now will read them.
  const [syncSelection] = useSyncSelection();
  const deviceIncluded = selectionIncludes(syncSelection, "device");

  if (device.isPending) {
    return (
      <>
        <PageHeader title="Device" subtitle="Reading the product info, battery and capability map." />
        <div className="row cols-2-1 row-start">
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
        <div className="section row cols-2-1 row-start">
          <Panel title="What to try">
            <div className="note-text">
              <p>
                This watch answers its product and battery questions only over an encrypted session. If the session
                failed before that, reconnect first.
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
          <Panel title="What this screen needs" note="From the watch">
            <dl className="kv">
              <div className="kv-row">
                <dt>Product info</dt>
                <dd>Model, firmware, serial</dd>
              </div>
              <div className="kv-row">
                <dt>Battery</dt>
                <dd>Level and charging state</dd>
              </div>
              <div className="kv-row">
                <dt>Features</dt>
                <dd>What this watch can read</dd>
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
            {watchFriendlyName(link, data.productModel)} · firmware {data.firmware} ·{" "}
            {capabilities.data
              ? `${formatInt(data.serviceCount)} services advertised`
              : "capabilities not read yet"}{" "}
            · {data.wearStatus.toLowerCase()}
          </>
        }
        freshness={<span className="freshness">Read {formatRelative(data.readAt, now)}</span>}
        actions={<Link className="btn" to="/connect">Connect a watch</Link>}
      />

      <div className="row cols-2-1 row-start">
        <Panel title="Link" note={link?.detail ?? "No session open"} actions={<StatusPill phase={link?.phase} />}>
          <div className="stack-sm">
            <div className="stat-row">
              <Stat
                area="device"
                icon={<IconClock />}
                label="Since"
                value={link ? isoClock(link.since) : "—"}
                sub={link ? formatRelative(link.since, now) : "No session"}
              />
              <Stat
                area="device"
                icon={
                  <IconBattery
                    className="battery-level"
                    level={battery}
                    charging={data.charging}
                    data-battery-tone={batteryTone(battery)}
                  />
                }
                label="Battery"
                value={battery === null ? "—" : battery}
                unit={battery === null ? undefined : "%"}
                sub={data.charging ? "Charging" : "On battery"}
              />
              <Stat
                area="device"
                icon={<IconRefresh />}
                label="Last sync"
                value={syncLog.data?.[0] ? isoClock(syncLog.data[0].finishedAt) : "—"}
                sub={
                  syncLog.data?.[0]
                    ? formatRelative(syncLog.data[0].finishedAt, now)
                    : "Never"
                }
              />
            </div>
            <dl className="kv">
              <div className="kv-row">
                <dt>Pairing</dt>
                <dd>{pairingLabel(link?.pairing)}</dd>
              </div>
              <div className="kv-row">
                <dt>Encryption</dt>
                <dd
                  title={
                    model
                      ? model.transactionsEncrypted
                        ? "Messages after sign-in are encrypted, as the watch requires."
                        : "Messages after sign-in are sent plaintext on this model."
                      : undefined
                  }
                >
                  {model ? (model.transactionsEncrypted ? "On" : "Off") : "—"}
                </dd>
              </div>
            </dl>
            <p className="note-text">
              The link runs over Bluetooth. A pair or a sync asks the watch for confirmation; the reads themselves
              never change a setting.
            </p>
          </div>
        </Panel>

        <Panel title="Identity" note="Product information">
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
            <div className="kv-row">
              <dt>Support</dt>
              <dd>
                <Pill tone={SUPPORT_TONE[modelSupport(model)]}>{supportLabel(model)}</Pill>
              </dd>
            </div>
            <div className="kv-row">
              <dt>Family</dt>
              <dd>{model?.family === "harmonyFit" ? "HarmonyOS Watch Fit" : "—"}</dd>
            </div>
            <div className="kv-row">
              <dt>Quirks</dt>
              <dd>
                {quirkSource === null
                  ? "Observed on this model"
                  : `Inherited from ${quirkSource}`}
              </dd>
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
              : capabilities.isPending
                ? "Reading the watch's feature list."
                : capabilitiesNotRead
                  ? "Not read yet."
                  : "The capability map could not be read."
          }
          actions={
            capabilities.data ? (
              <Segmented label="Capability status" value={filter} options={FILTERS} onChange={setFilter} />
            ) : undefined
          }
        >
          {capabilities.data === undefined ? (
            capabilities.isPending ? (
              <LoadingRows rows={8} label="Loading capabilities" />
            ) : capabilitiesNotRead ? (
              <EmptyState title="Capabilities have not been read yet" action={syncAction}>
                {deviceIncluded
                  ? "A sync reads the watch’s capability map on the same connection it uses for the device information, so no extra request is sent and nothing on the watch changes."
                  : "The Device area is not in your sync selection, so the capability map has never been read on this computer. This button reads the device area once; you can also add Device in the top bar’s Sync now."}
              </EmptyState>
            ) : (
              <ErrorBlock
                title="The capability map could not be read"
                message={errorMessage(capabilities.error)}
                onRetry={() => void capabilities.refetch()}
              />
            )
          ) : rows.length === 0 ? (
            <EmptyState
              title="No capability map"
              action={<Link className="btn btn-sm" to="/connect">Connect the watch</Link>}
            >
              The watch has not said which features it supports. Connect it and read again.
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
          {capabilities.data ? (
            <div className="table-foot">
              <span>Not verified means the watch advertises it but no read has returned data yet.</span>
              <span>{capabilities.data.services.length} services shown below</span>
            </div>
          ) : null}
        </Panel>
      </div>

      <div className="section">
        <Panel
          title="Sync log"
          note={syncNote}
          footer={
            <div className="spread">
              <Link className="panel-link" to="/diagnostics">Open the trace →</Link>
              {syncRuns.length > SYNC_PREVIEW_COUNT ? (
                <button
                  type="button"
                  className="btn btn-sm"
                  aria-expanded={showAllSyncs}
                  onClick={() => setShowAllSyncs((value) => !value)}
                >
                  {showAllSyncs ? "Show fewer" : `Show all (${formatInt(syncRuns.length)})`}
                </button>
              ) : null}
            </div>
          }
        >
          {syncLog.isPending ? (
            <LoadingRows rows={6} label="Loading the sync log" />
          ) : syncLog.isError ? (
            <ErrorBlock message={errorMessage(syncLog.error)} onRetry={() => void syncLog.refetch()} />
          ) : syncRuns.length === 0 ? (
            <EmptyState title="No syncs yet">A sync writes one row per area; the first one appears here.</EmptyState>
          ) : (
            <SyncSessions runs={previewed} />
          )}
        </Panel>
      </div>

      <div className="section">
        <Panel title="Advertised services" note="Names the watch reports">
          {capabilities.data === undefined ? (
            capabilities.isPending ? (
              <LoadingRows rows={2} label="Loading the services" />
            ) : capabilitiesNotRead ? (
              <EmptyState title="Services have not been read yet" action={syncAction}>
                {deviceIncluded
                  ? "Not read yet. A sync reads the watch’s services on the same connection it uses for the device information, so no extra request is sent."
                  : "The Device area is not in your sync selection, so the service list has never been read on this computer. This button reads the device area once; you can also add Device in the top bar’s Sync now."}
              </EmptyState>
            ) : (
              <ErrorBlock
                title="The services could not be read"
                message={errorMessage(capabilities.error)}
                onRetry={() => void capabilities.refetch()}
              />
            )
          ) : capabilities.data.services.length === 0 ? (
            <EmptyState title="No services reported">The watch reported no services.</EmptyState>
          ) : (
            <div className="inline" style={{ gap: 8 }}>
              {capabilities.data.services.map((service) => (
                <span key={service.id} className="pill pill-outline">
                  {service.name} · {service.commands} commands
                </span>
              ))}
            </div>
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

/**
 * The sync log's two layouts for the sessions it is given (newest first).
 *
 * Exported so the Device test can prove the "5, then all" preview in static markup: the toggle's
 * state lives in the screen, and only the resulting slice reaches this component.
 */
export function SyncSessions({ runs }: { runs: SyncRun[] }) {
  return (
    <>
      <div className="sync-cards">
        {runs.map((run) => {
          const summary = syncRunSummary(run);
          const failed = run.areas.filter((area) => area.state === "failed");
          return (
            <div className="sync-card" key={run.id}>
              <div className="spread">
                <span className="list-title">
                  {isoClock(run.startedAt)} · {run.trigger}
                </span>
                <Pill tone={PILL_TONE[summary.tone]}>{summary.label}</Pill>
              </div>
              <div className="list-sub">
                {formatInt(run.records)} records · {formatDuration(run.durationMs / 1000)} ·{" "}
                {formatRelative(run.startedAt, dataSource.now())}
              </div>
              {failed.length > 0 ? (
                <div className="list-sub">
                  {failed.map((area) => `${area.label}: ${area.message ?? "failed"}`).join(" · ")}
                </div>
              ) : null}
              {summary.skipped > 0 ? (
                <div className="list-sub">{summary.skipped} not read</div>
              ) : null}
              {summary.unreachable ? (
                <div className="list-sub">{UNREACHABLE_SYNC_NOTE}</div>
              ) : failed.length === 0 && summary.skipped === 0 && summary.kind !== "ok" ? (
                <div className="list-sub">{summary.detail}</div>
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
            {runs.map((run) => (
              <SyncRow key={run.id} run={run} />
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

function SyncRow({ run }: { run: SyncRun }) {
  const summary = syncRunSummary(run);
  const failed = run.areas.filter((area) => area.state === "failed");
  const skipped = run.areas.filter((area) => area.state === "skipped");
  return (
    <tr className={summary.tone === "error" ? "failed" : undefined}>
      <td>
        {isoClock(run.startedAt)}
        <div className="sub">{formatRelative(run.startedAt, dataSource.now())}</div>
      </td>
      <td>{run.trigger}</td>
      <td className="num">{formatInt(run.records)}</td>
      <td className="num">{formatDuration(run.durationMs / 1000)}</td>
      <td style={{ whiteSpace: "normal" }}>
        <Pill tone={PILL_TONE[summary.tone]}>{summary.label}</Pill>
        {failed.length > 0 ? (
          <div className="sub">
            {failed.map((area) => `${area.label}: ${area.message ?? "failed"}`).join(" · ")}
          </div>
        ) : skipped.length > 0 ? (
          <div className="sub">
            {skipped.map((area) => `${area.label} not read`).join(" · ")}
          </div>
        ) : summary.kind !== "ok" && !summary.unreachable && run.note ? (
          <div className="sub">{run.note}</div>
        ) : null}
        {summary.unreachable ? <div className="sub">{UNREACHABLE_SYNC_NOTE}</div> : null}
      </td>
    </tr>
  );
}

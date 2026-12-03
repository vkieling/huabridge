/**
 * Watchfaces: the faces the last `27` read listed, with activate and delete actions.
 *
 * The list and names come from the watchfaces area's cache document (one `27/02` plus one `27/06`
 * per read). The flag bits are tag `05` of each face; tag `07` is the separate expanded type and is
 * never used as a family flag here. Activating and deleting are `27/03` writes; installing a
 * `.hwt` (phase 4) is not offered by this screen.
 *
 * `Set as active` is one explicit user action and starts immediately. `Delete` keeps its
 * confirmation dialog. A change is one connection: the backend reads the list, sends one
 * operation, reads it again and writes the new list to the cache. The screen invalidates the
 * device query afterwards and shows the returned list until the refetch lands. Activation errors
 * stay inline above the table; a delete error stays inside its dialog.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage, usingMockSource } from "../data";
import { formatInt, formatRelative } from "../data/format";
import type { WatchfaceInfo, WatchfaceOperation } from "../data/types";
import { keys } from "../lib/keys";
import { isExperimentalModel } from "../lib/model-support";
import { setMusicManageBusy } from "../lib/music-manage";
import { useWriteBlockedReason } from "../lib/platform";
import { areaStyle } from "../components/areas";
import { IconRefresh } from "../components/icons";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
} from "../components/ui";
import WatchfaceManageDialog from "./watchfaces/WatchfaceManageDialog";

/** The flag bits in `27/02` tag `05`, in bit order, with the label the screen prints. */
const FLAGS: { key: keyof WatchfaceInfo; label: string }[] = [
  { key: "factory", label: "Factory" },
  { key: "editable", label: "Editable" },
  { key: "video", label: "Video" },
  { key: "photo", label: "Photo" },
  { key: "trial", label: "Trial" },
  { key: "kaleidoscope", label: "Kaleidoscope" },
];

/**
 * The mock-only screenshot states: `?watchface=delete` opens the delete dialog and
 * `?watchface=switching` shows the first non-current face in its in-flight state. It reads both
 * the real query and the hash query because the app is served from `dist/` with a hash router. In
 * a Tauri build it is inert.
 */
function screenshotWatchface(): "delete" | "switching" | null {
  if (!usingMockSource || typeof window === "undefined") return null;
  const search = new URLSearchParams(window.location.search);
  const direct = search.get("watchface");
  if (direct === "delete" || direct === "switching") return direct;
  const hash = window.location.hash;
  const inside = new URLSearchParams(hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "");
  const value = inside.get("watchface");
  return value === "delete" || value === "switching" ? value : null;
}

interface PendingOperation {
  fileName: string;
  operation: WatchfaceOperation;
}

export default function Watchfaces() {
  const { openSync, syncBusy, uploadBusy, manageBusy, startupBusy } = useAppActions();
  const queryClient = useQueryClient();
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const connection = useQuery({ queryKey: keys.connection, queryFn: () => dataSource.connection() });
  const now = dataSource.now();
  const busy = syncBusy || uploadBusy || manageBusy || startupBusy === true;
  const model = connection.data?.model;
  const experimental = isExperimentalModel(model);
  const modelName = model?.displayName ?? "This watch";
  // Activating and deleting are live writes; the platform gate disables both with one reason.
  const writeBlocked = useWriteBlockedReason(demo.data?.enabled === true);
  const [manageTarget, setManageTarget] = useState<WatchfaceInfo | null>(null);
  const [manageOperation, setManageOperation] = useState<WatchfaceOperation>("delete");
  const [screenshotDismissed, setScreenshotDismissed] = useState(false);
  const [pendingOperation, setPendingOperation] = useState<PendingOperation | null>(null);
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [screenError, setScreenError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const faces = device.data?.watchfaces ?? [];
  const screenshot = screenshotWatchface();
  // The mock-only delete state selects the first face the action is allowed on. The switching
  // state is a rendered default rather than an effect: it never calls the backend.
  const screenshotDeleteTarget =
    screenshot === "delete" && !screenshotDismissed
      ? (faces.find((face) => !face.active && !face.factory) ?? null)
      : null;
  const target = manageTarget ?? screenshotDeleteTarget;
  const targetOperation: WatchfaceOperation =
    manageTarget === null ? "delete" : manageOperation;
  const screenshotPending: PendingOperation | null =
    screenshot === "switching" && !screenshotDismissed && pendingOperation === null
      ? (() => {
          const face = faces.find((candidate) => !candidate.active);
          return face === undefined
            ? null
            : { fileName: face.fileName, operation: "activate" as const };
        })()
      : null;
  const pending = pendingOperation ?? screenshotPending;
  const working = pending !== null;

  const readAction = (
    <button type="button" className="btn btn-sm" onClick={() => openSync(["watchfaces"])} disabled={busy || working}>
      <IconRefresh size={13} />
      Read watchfaces
    </button>
  );

  async function runOperation(
    face: WatchfaceInfo,
    operation: WatchfaceOperation,
  ): Promise<boolean> {
    setScreenError(null);
    setDialogError(null);
    setNotice(null);
    setPendingOperation({ fileName: face.fileName, operation });
    setMusicManageBusy(true, "watchface");
    try {
      const result = await dataSource.manageWatchface({
        fileName: face.fileName,
        operation,
        confirmed: true,
        // Set only after the dialog that names the experimental model.
        experimentalConfirmed: true,
      });
      await queryClient.invalidateQueries({ queryKey: keys.device });
      setNotice(
        operation === "activate"
          ? `The watch now shows ${result.faces.find((candidate) => candidate.active)?.name ?? face.name}.`
          : `Deleted ${face.name || face.fileName} from the watch. Reinstall it with Huawei Health if you want it back.`,
      );
      return true;
    } catch (failure) {
      const message = errorMessage(failure);
      if (operation === "activate") {
        setScreenError(message);
      } else {
        setDialogError(message);
      }
      // A not-applied answer still carries the watch's real list; the backend cached it before
      // returning the error. Refetch so the screen shows that state.
      await queryClient.invalidateQueries({ queryKey: keys.device });
      return false;
    } finally {
      setPendingOperation(null);
      setMusicManageBusy(false);
    }
  }

  function activate(face: WatchfaceInfo) {
    if (busy || working) return;
    if (!experimental) {
      void runOperation(face, "activate");
      return;
    }
    // An experimental model borrows a verified model's write path, so the first activation asks once.
    setScreenError(null);
    setDialogError(null);
    setNotice(null);
    setManageOperation("activate");
    setManageTarget(face);
  }

  function startDelete(face: WatchfaceInfo) {
    if (busy || working) return;
    setScreenError(null);
    setDialogError(null);
    setNotice(null);
    setManageOperation("delete");
    setManageTarget(face);
  }

  async function confirmManage() {
    if (target === null || working) return;
    const applied = await runOperation(target, targetOperation);
    if (applied) {
      setManageTarget(null);
      setScreenshotDismissed(true);
      setDialogError(null);
    }
  }

  if (device.isPending) {
    return (
      <>
        <PageHeader title="Watchfaces" subtitle="Reading the installed faces from the last watch sync." />
        <Panel title="Installed faces">
          <LoadingBlock rows={6} />
        </Panel>
      </>
    );
  }

  if (device.isError) {
    return (
      <>
        <PageHeader title="Watchfaces" subtitle="The installed faces could not be read from the cache." />
        <ErrorBlock message={errorMessage(device.error)} onRetry={() => void device.refetch()} />
      </>
    );
  }

  const active = faces.find((face) => face.active);
  const summaries = FLAGS.map(({ key, label }) => ({
    label,
    count: faces.filter((face) => face[key] === true).length,
  }));

  return (
    <>
      <PageHeader
        title="Watchfaces"
        subtitle={
          faces.length === 0
            ? "No installed face is in the last snapshot."
            : `${formatInt(faces.length)} installed ${faces.length === 1 ? "face" : "faces"} · ${
                active ? `active: ${active.name}` : "the watch flagged no active face"
              }`
        }
        freshness={<span className="freshness">Read {formatRelative(device.data.readAt, now)}</span>}
        actions={readAction}
      />

      <div className="section">
        <Panel
          title="Installed faces"
          note="Names, versions and flags from the last watchface read. Installing a new face is not available in this build."
          footer={
            <div className="spread">
              <Link className="panel-link" to="/settings">
                Watch settings →
              </Link>
              <span>Activating or deleting a face changes the watch.</span>
            </div>
          }
        >
          {faces.length === 0 ? (
            <EmptyState
              title="No watchfaces have been read"
              action={
                <button type="button" className="btn btn-sm" onClick={() => openSync(["watchfaces"])} disabled={busy || working}>
                  Read the watchface area
                </button>
              }
            >
              The watchfaces area is opt-in in the sync selection. A scoped read lists the installed
              faces and their display names without changing them.
            </EmptyState>
          ) : (
            <>
              <div className="inline" style={{ gap: 8, flexWrap: "wrap", marginBottom: 14 }}>
                {summaries.map(({ label, count }) => (
                  <span key={label} className="pill pill-outline">
                    {label} · {formatInt(count)}
                  </span>
                ))}
              </div>
              {writeBlocked !== null ? (
                <div className="notice notice-warning" role="status" style={{ marginBottom: 12 }}>
                  <div>{writeBlocked}</div>
                </div>
              ) : null}
              {screenError !== null ? (
                <div className="notice notice-warning" role="alert" style={{ marginBottom: 12 }}>
                  <div className="spread">
                    <div>{screenError}</div>
                    <button type="button" className="btn btn-sm" onClick={() => setScreenError(null)}>
                      Dismiss
                    </button>
                  </div>
                </div>
              ) : null}
              {notice !== null ? (
                <div className="notice" role="status">
                  <div>{notice}</div>
                </div>
              ) : null}
              <div className="table-wrap">
                <table className="table watchface-table">
                  <caption className="sr-only">Installed watchfaces, with their version and flags</caption>
                  <thead>
                    <tr>
                      <th scope="col">Face</th>
                      <th scope="col">Version</th>
                      <th scope="col">Flags</th>
                      <th scope="col">State</th>
                      <th scope="col">Actions</th>
                    </tr>
                  </thead>
                  <tbody>
                    {faces.map((face) => (
                      <FaceRow
                        key={face.fileName || face.name}
                        face={face}
                        busy={busy || working || writeBlocked !== null}
                        pending={pending}
                        onActivate={activate}
                        onDelete={startDelete}
                      />
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </Panel>
      </div>

      <WatchfaceManageDialog
        open={target !== null}
        onOpenChange={(open) => {
          if (!open && !working) {
            setManageTarget(null);
            setScreenshotDismissed(true);
            setDialogError(null);
          }
        }}
        face={target}
        operation={targetOperation}
        demoOn={demo.data?.enabled === true}
        busy={pending?.operation === targetOperation}
        error={dialogError}
        experimental={experimental}
        modelName={modelName}
        blockedReason={writeBlocked}
        onConfirm={() => void confirmManage()}
      />
    </>
  );
}

function FaceRow({
  face,
  busy,
  pending,
  onActivate,
  onDelete,
}: {
  face: WatchfaceInfo;
  busy: boolean;
  pending: PendingOperation | null;
  onActivate: (face: WatchfaceInfo) => void;
  onDelete: (face: WatchfaceInfo) => void;
}) {
  const flags = FLAGS.filter(({ key }) => face[key] === true);
  const canDelete = !face.factory && !face.active;
  const rowPending = pending?.fileName === face.fileName ? pending.operation : null;
  return (
    <tr aria-current={face.active ? "true" : undefined}>
      <td className="identity">
        <span className="list-title">{face.name}</span>
        {face.fileName ? <div className="sub mono">{face.fileName}</div> : null}
      </td>
      <td className="mono">{face.version || "—"}</td>
      <td style={{ whiteSpace: "normal" }}>
        <div className="inline" style={{ gap: 6, flexWrap: "wrap" }}>
          {flags.length === 0 ? (
            <span className="muted">No named flag</span>
          ) : (
            flags.map(({ key, label }) => (
              <span key={key} className="pill pill-outline">
                {label}
              </span>
            ))
          )}
        </div>
      </td>
      <td>
        {face.active ? (
          <span className="pill pill-area" style={areaStyle("watchfaces")}>
            Active
          </span>
        ) : (
          <span className="muted">—</span>
        )}
      </td>
      <td>
        {face.active ? (
          <span className="muted">Showing</span>
        ) : rowPending === "activate" ? (
          <span className="muted" role="status">
            Switching…
          </span>
        ) : rowPending === "delete" ? (
          <span className="muted" role="status">
            Deleting…
          </span>
        ) : (
          <div className="inline" style={{ gap: 8, flexWrap: "wrap" }}>
            <button
              type="button"
              className="btn btn-sm"
              disabled={busy}
              onClick={() => onActivate(face)}
            >
              Set as active
            </button>
            {canDelete ? (
              <button
                type="button"
                className="btn btn-sm btn-danger"
                disabled={busy}
                onClick={() => onDelete(face)}
              >
                Delete
              </button>
            ) : null}
          </div>
        )}
      </td>
    </tr>
  );
}

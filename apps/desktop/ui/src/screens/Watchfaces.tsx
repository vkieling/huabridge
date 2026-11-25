/**
 * Watchfaces: the faces the last `27` read listed, with activate and delete actions.
 *
 * The list and names come from the watchfaces area's cache document (one `27/02` plus one `27/06`
 * per read). The flag bits are tag `05` of each face; tag `07` is the separate expanded type and is
 * never used as a family flag here. Activating and deleting are `27/03` writes; installing a
 * `.hwt` (phase 4) is not offered by this screen.
 *
 * A change is one connection: the backend reads the list, sends one operation, reads it again and
 * writes the new list to the cache. The screen invalidates the device query afterwards and shows
 * the returned list until the refetch lands. A watch refusal stays inside the confirmation dialog.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage, usingMockSource } from "../data";
import { formatInt, formatRelative } from "../data/format";
import type { WatchfaceInfo, WatchfaceOperation } from "../data/types";
import { keys } from "../lib/keys";
import { setMusicManageBusy } from "../lib/music-manage";
import { IconRefresh } from "../components/icons";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  Pill,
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
 * The mock-only screenshot state: `?watchface=activate|delete` opens the matching dialog with the
 * first suitable face. It reads both the real query and the hash query because the app is served
 * from `dist/` with a hash router. In a Tauri build it is inert.
 */
function screenshotWatchface(): WatchfaceOperation | null {
  if (!usingMockSource || typeof window === "undefined") return null;
  const search = new URLSearchParams(window.location.search);
  const direct = search.get("watchface");
  if (direct === "activate" || direct === "delete") return direct;
  const hash = window.location.hash;
  const inside = new URLSearchParams(hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "");
  const value = inside.get("watchface");
  return value === "activate" || value === "delete" ? value : null;
}

interface ManageTarget {
  face: WatchfaceInfo;
  operation: WatchfaceOperation;
}

export default function Watchfaces() {
  const { openSync, syncBusy, uploadBusy, manageBusy, startupBusy } = useAppActions();
  const queryClient = useQueryClient();
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const now = dataSource.now();
  const busy = syncBusy || uploadBusy || manageBusy || startupBusy === true;
  const [manualTarget, setManualTarget] = useState<ManageTarget | null>(null);
  const [screenshotDismissed, setScreenshotDismissed] = useState(false);
  const [working, setWorking] = useState(false);
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const faces = device.data?.watchfaces ?? [];
  const screenshot = screenshotWatchface();
  // The mock-only screenshot state selects the first face the action is allowed on. It is a
  // rendered default rather than an effect: closing the dialog dismisses it.
  const autoTarget: ManageTarget | null =
    screenshot !== null && !screenshotDismissed
      ? (() => {
          const face =
            screenshot === "activate"
              ? faces.find((candidate) => !candidate.active)
              : faces.find((candidate) => !candidate.active && !candidate.factory);
          return face === undefined ? null : { face, operation: screenshot };
        })()
      : null;
  const target = manualTarget ?? autoTarget;

  const readAction = (
    <button type="button" className="btn btn-sm" onClick={() => openSync(["watchfaces"])} disabled={busy}>
      <IconRefresh size={13} />
      Read watchfaces
    </button>
  );

  function start(face: WatchfaceInfo, operation: WatchfaceOperation) {
    setDialogError(null);
    setNotice(null);
    setManualTarget({ face, operation });
  }

  async function confirm() {
    if (target === null || working) return;
    setWorking(true);
    setDialogError(null);
    setMusicManageBusy(true, "watchface");
    try {
      const result = await dataSource.manageWatchface({
        fileName: target.face.fileName,
        operation: target.operation,
        confirmed: true,
      });
      setManualTarget(null);
      setScreenshotDismissed(true);
      await queryClient.invalidateQueries({ queryKey: keys.device });
      setNotice(
        result.operation === "activate"
          ? `The watch now shows ${result.faces.find((face) => face.active)?.name ?? target.face.name}.`
          : `Deleted ${target.face.name || target.face.fileName} from the watch. Reinstall it with Huawei Health if you want it back.`,
      );
    } catch (failure) {
      setDialogError(errorMessage(failure));
      // A not-applied answer still carries the watch's real list; the backend cached it before
      // returning the error. Refetch so the screen behind the dialog shows that state.
      await queryClient.invalidateQueries({ queryKey: keys.device });
    } finally {
      setWorking(false);
      setMusicManageBusy(false);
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
                <button type="button" className="btn btn-sm" onClick={() => openSync(["watchfaces"])} disabled={busy}>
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
              {notice !== null ? (
                <div className="notice" role="status">
                  <div>{notice}</div>
                </div>
              ) : null}
              <div className="table-wrap">
                <table className="table">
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
                        busy={busy || working}
                        onStart={start}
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
            setManualTarget(null);
            setScreenshotDismissed(true);
            setDialogError(null);
          }
        }}
        face={target?.face ?? null}
        operation={target?.operation ?? "activate"}
        demoOn={demo.data?.enabled === true}
        busy={working}
        error={dialogError}
        onConfirm={() => void confirm()}
      />
    </>
  );
}

function FaceRow({
  face,
  busy,
  onStart,
}: {
  face: WatchfaceInfo;
  busy: boolean;
  onStart: (face: WatchfaceInfo, operation: WatchfaceOperation) => void;
}) {
  const flags = FLAGS.filter(({ key }) => face[key] === true);
  const canDelete = !face.factory && !face.active;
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
      <td>{face.active ? <Pill tone="positive">Active</Pill> : <span className="muted">—</span>}</td>
      <td>
        {face.active ? (
          <span className="muted">Showing</span>
        ) : (
          <div className="inline" style={{ gap: 8, flexWrap: "wrap" }}>
            <button
              type="button"
              className="btn btn-sm"
              disabled={busy}
              onClick={() => onStart(face, "activate")}
            >
              Set as active
            </button>
            {canDelete ? (
              <button
                type="button"
                className="btn btn-sm btn-danger"
                disabled={busy}
                onClick={() => onStart(face, "delete")}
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

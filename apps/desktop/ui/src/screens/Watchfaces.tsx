/**
 * Watchfaces: the faces the last `27` read listed, read-only.
 *
 * The list and names come from the watchfaces area's cache document (one `27/02` plus one `27/06`
 * per read). The flag bits are tag `05` of each face; tag `07` is the separate expanded type and is
 * never used as a family flag here. Uploading, activating and deleting a face are phase 3/4 work
 * and are not offered by this screen.
 */

import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { formatInt, formatRelative } from "../data/format";
import type { WatchfaceInfo } from "../data/types";
import { keys } from "../lib/keys";
import { IconRefresh } from "../components/icons";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  Pill,
} from "../components/ui";

/** The flag bits in `27/02` tag `05`, in bit order, with the label the screen prints. */
const FLAGS: { key: keyof WatchfaceInfo; label: string }[] = [
  { key: "factory", label: "Factory" },
  { key: "editable", label: "Editable" },
  { key: "video", label: "Video" },
  { key: "photo", label: "Photo" },
  { key: "trial", label: "Trial" },
  { key: "kaleidoscope", label: "Kaleidoscope" },
];

export default function Watchfaces() {
  const { openSync, syncBusy, uploadBusy } = useAppActions();
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });
  const now = dataSource.now();
  const busy = syncBusy || uploadBusy;

  const readAction = (
    <button type="button" className="btn btn-sm" onClick={() => openSync(["watchfaces"])} disabled={busy}>
      <IconRefresh size={13} />
      Read watchfaces
    </button>
  );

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

  const faces = device.data.watchfaces;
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
          note="Names, versions and flags from the watch's 27/02 and 27/06 replies. This screen changes nothing on the watch."
          footer={
            <div className="spread">
              <Link className="panel-link" to="/settings">
                Watch settings →
              </Link>
              <span>Uploading or deleting a face is not available in this build.</span>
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
              <div className="table-wrap">
                <table className="table">
                  <caption className="sr-only">Installed watchfaces, with their version and flags</caption>
                  <thead>
                    <tr>
                      <th scope="col">Face</th>
                      <th scope="col">Version</th>
                      <th scope="col">Flags</th>
                      <th scope="col">State</th>
                    </tr>
                  </thead>
                  <tbody>
                    {faces.map((face) => (
                      <FaceRow key={face.fileName || face.name} face={face} />
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </Panel>
      </div>
    </>
  );
}

function FaceRow({ face }: { face: WatchfaceInfo }) {
  const flags = FLAGS.filter(({ key }) => face[key] === true);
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
    </tr>
  );
}

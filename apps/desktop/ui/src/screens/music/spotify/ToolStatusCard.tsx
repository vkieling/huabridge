/**
 * The Spotify tool card: spotDL plus the existing yt-dlp and ffmpeg, their versions, and the
 * install hint for each.
 *
 * A missing tool is a first-class state, not an error banner. When all three work the card collapses
 * into one line with a paths disclosure, the same pattern the YouTube tab uses. `Check again`
 * re-runs discovery and installs nothing.
 */

import { Pill } from "../../../components/ui";
import type { SpotifyToolStatus, YoutubeToolInfo } from "../../../data/types";
import { ProblemText } from "../youtube/ToolStatusCard";

function ToolRow({
  name,
  command,
  info,
  checking,
  onCheck,
}: {
  name: string;
  command: string;
  info: YoutubeToolInfo;
  checking: boolean;
  onCheck: () => void;
}) {
  const ready = info.found && info.problem === null;
  return (
    <li className="youtube-tool-row">
      <div className="spread" style={{ alignItems: "flex-start" }}>
        <div>
          <div className="inline" style={{ gap: 8 }}>
            <span className="mono">{name}</span>
            {ready ? (
              <Pill tone="positive">Ready</Pill>
            ) : info.found ? (
              <Pill tone="warning">Version unknown</Pill>
            ) : (
              <Pill tone="warning">Not found</Pill>
            )}
          </div>
          {info.found && info.version ? (
            <div className="list-sub mono">{info.version}</div>
          ) : null}
          {info.found && info.path ? (
            <div className="small muted youtube-path mono">{info.path}</div>
          ) : null}
        </div>
        {ready ? null : (
          <button
            type="button"
            className="btn btn-sm"
            onClick={onCheck}
            disabled={checking}
            aria-label={`Check again for ${name}`}
          >
            {checking ? "Checking…" : "Check again"}
          </button>
        )}
      </div>
      {info.problem ? <ProblemText problem={info.problem} command={command} /> : null}
    </li>
  );
}

function toolLabel(name: string, info: YoutubeToolInfo): string {
  return info.version ? `${name} ${info.version}` : name;
}

export default function SpotifyToolStatusCard({
  status,
  checking,
  onCheck,
}: {
  status: SpotifyToolStatus;
  checking: boolean;
  onCheck: () => void;
}) {
  const rows: [string, string, YoutubeToolInfo][] = [
    ["spotdl", "pipx install spotdl", status.spotdl],
    ["yt-dlp", "brew install yt-dlp", status.ytDlp],
    ["ffmpeg", "brew install ffmpeg", status.ffmpeg],
  ];
  const ready = rows.every(([, , info]) => info.found && info.problem === null);

  if (ready) {
    return (
      <section className="youtube-block">
        <details className="youtube-tools-ready">
          <summary className="youtube-tools-summary">
            <span>
              {toolLabel("spotDL", status.spotdl)}, {toolLabel("yt-dlp", status.ytDlp)} and{" "}
              {toolLabel("ffmpeg", status.ffmpeg)} ready
            </span>
            <span className="small muted">Show paths</span>
          </summary>
          <div className="stack-sm youtube-tools-paths">
            {rows.map(([name, , info]) => (
              <div key={name}>
                <span className="mono">{name}</span>
                {info.path ? (
                  <span className="small muted youtube-path mono"> {info.path}</span>
                ) : null}
              </div>
            ))}
            <div>
              <button
                type="button"
                className="btn btn-sm"
                onClick={onCheck}
                disabled={checking}
                aria-label="Check again for spotDL, yt-dlp and ffmpeg"
              >
                {checking ? "Checking…" : "Check again"}
              </button>
            </div>
          </div>
        </details>
      </section>
    );
  }

  return (
    <section className="youtube-block stack-sm" aria-labelledby="spotify-tools-heading">
      <div className="spread">
        <h3 className="section-title" id="spotify-tools-heading">
          Tools
        </h3>
        <span className="small muted">Found on this computer; nothing is installed for you.</span>
      </div>
      <ul className="stack-sm youtube-tool-list">
        {rows.map(([name, command, info]) => (
          <ToolRow
            key={name}
            name={name}
            command={command}
            info={info}
            checking={checking}
            onCheck={onCheck}
          />
        ))}
      </ul>
    </section>
  );
}

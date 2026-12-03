/**
 * The YouTube tool card: both Homebrew executables, their versions, and the install hint.
 *
 * A missing tool is a first-class state, not an error banner. The panel keeps its library usable, so
 * the card only speaks for the download side; `Check again` re-runs discovery and installs nothing.
 */

import { useState } from "react";

import { Pill } from "../../../components/ui";
import type { YoutubeToolInfo, YoutubeToolStatus } from "../../../data/types";

/** A command the user can copy. The onclick copies it; the code stays selectable as text. */
function CopyableCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);

  async function copy() {
    try {
      await navigator.clipboard?.writeText(command);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1_500);
    } catch {
      // Clipboard access can be denied; the code span is still selectable by hand.
    }
  }

  return (
    <button
      type="button"
      className="youtube-command"
      onClick={() => void copy()}
      aria-label={`Copy ${command}`}
      title="Copy command"
    >
      <code>{command}</code>
      <span className="small muted">{copied ? "Copied" : "Copy"}</span>
    </button>
  );
}

/**
 * The problem sentence with each backticked command rendered as a code span.
 *
 * The backend owns the sentence (`ToolInfo.problem`); the panel only highlights the command it names
 * and makes it copyable. A problem without a command still gets the Homebrew hint after the text.
 */
export function ProblemText({ problem, command }: { problem: string; command: string }) {
  const parts = problem.split("`");
  const hasCommand = parts.length > 1;

  return (
    <p className="youtube-problem">
      {parts.map((part, index) =>
        index % 2 === 1 ? (
          <CopyableCommand key={index} command={part} />
        ) : (
          <span key={index}>{part}</span>
        ),
      )}
      {hasCommand ? null : (
        <>
          {" "}
          <CopyableCommand command={command} />
        </>
      )}
    </p>
  );
}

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

export default function ToolStatusCard({
  status,
  checking,
  onCheck,
}: {
  status: YoutubeToolStatus;
  checking: boolean;
  onCheck: () => void;
}) {
  const ready = [status.ytDlp, status.ffmpeg].every(
    (info) => info.found && info.problem === null,
  );

  // Once both tools work there is nothing to fix: one line is enough, and the paths move into a
  // disclosure for the rare "found the wrong copy" case.
  if (ready) {
    const rows: [string, YoutubeToolInfo][] = [
      ["yt-dlp", status.ytDlp],
      ["ffmpeg", status.ffmpeg],
    ];
    return (
      <section className="youtube-block">
        <details className="youtube-tools-ready">
          <summary className="youtube-tools-summary">
            <span>
              {toolLabel("yt-dlp", status.ytDlp)} and {toolLabel("ffmpeg", status.ffmpeg)} ready
            </span>
            <span className="small muted">Show paths</span>
          </summary>
          <div className="stack-sm youtube-tools-paths">
            {rows.map(([name, info]) => (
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
                aria-label="Check again for yt-dlp and ffmpeg"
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
    <section className="youtube-block stack-sm" aria-labelledby="youtube-tools-heading">
      <div className="spread">
        <h3 className="section-title" id="youtube-tools-heading">
          Tools
        </h3>
        <span className="small muted">Found on this computer; nothing is installed for you.</span>
      </div>
      <ul className="stack-sm youtube-tool-list">
        <ToolRow
          name="yt-dlp"
          command="brew install yt-dlp"
          info={status.ytDlp}
          checking={checking}
          onCheck={onCheck}
        />
        <ToolRow
          name="ffmpeg"
          command="brew install ffmpeg"
          info={status.ffmpeg}
          checking={checking}
          onCheck={onCheck}
        />
      </ul>
    </section>
  );
}

/** `yt-dlp 2026.11.23`, or just the tool name when it reported no version. */
function toolLabel(name: string, info: YoutubeToolInfo): string {
  return info.version ? `${name} ${info.version}` : name;
}

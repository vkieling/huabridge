/**
 * The Spotify tab: a visible but disabled entry with its reason.
 *
 * The tab is not selectable; this panel is reachable by `?tab=spotify` and by keyboard focus on the
 * disabled tab, so the explanation is not hidden behind an unreachable state. It is not a source
 * panel: nothing here can download or upload.
 */

import { Panel, Pill } from "../../components/ui";

export default function SpotifySource({ note }: { note: string }) {
  return (
    <Panel
      title={
        <span className="inline" style={{ gap: 8 }}>
          Spotify <Pill tone="warning">Coming later</Pill>
        </span>
      }
      note={note}
    >
      <div className="stack-sm">
        <p className="note-text">
          Spotify's Web API provides metadata, search and playback control, but not audio files.
          Playback is DRM-protected and the developer terms forbid downloading or re-recording
          tracks.
        </p>
        <p className="note-text">
          A future integration could only show what you have and control playback on another
          device; it cannot put a Spotify track on the watch.
        </p>
        <div className="notice">
          <div>
            <strong>Use Files meanwhile.</strong> An audio file already on this Mac can go to the
            watch today, with the same limits and confirmation as every other source.
          </div>
        </div>
      </div>
    </Panel>
  );
}

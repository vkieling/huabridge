/**
 * The YouTube source panel — lane **Y3** replaces this body.
 *
 * One source covers `youtube.com`, `youtu.be` and `music.youtube.com` links. The panel will, in
 * order: show the one-time notice (YouTube contact, terms of service, user responsibility), report
 * a missing `yt-dlp`/`ffmpeg` with the Homebrew command, take a public playlist URL, list its items
 * with duration and estimated size, download the checked ones into the app-local library, and send
 * a chosen library track through the existing confirmation dialog and transfer queue.
 *
 * Everything it needs already exists on the contract:
 * - `dataSource.youtubeToolStatus`, `youtubeAcceptNotice`, `youtubeResolvePlaylist`,
 *   `youtubeDownload`, `youtubeCancelDownload`, `libraryTracks`, `libraryDelete`,
 *   `uploadLibraryTrack`;
 * - the mock answers all of them (`?youtube=notice|missing-yt-dlp|missing-ffmpeg`);
 * - `checkTrackFit`, `estimateTransferSeconds` and `UploadDialog` from the existing queue path.
 *
 * The placeholder is deliberately static: no command runs until the lane lands.
 */

import { Panel } from "../../components/ui";

export default function YoutubeSource() {
  return (
    <Panel title="YouTube" note="Coming in this round">
      <div className="stack-sm">
        <p className="note-text">
          Paste a public YouTube, <span className="mono">youtu.be</span> or YouTube Music playlist
          link. The app reads it with your own Homebrew-installed{" "}
          <span className="mono">yt-dlp</span>, downloads the items you pick as MP3 128 kbps into a
          library on this Mac, and sends a chosen track to the watch through the normal queue.
        </p>
        <p className="note-text">
          Nothing is bundled or installed for you: a missing tool will say so and name the Homebrew
          command. Private and Liked playlists need cookies and stay out of scope.
        </p>
        <div className="notice notice-accent" role="status">
          <div>
            <strong>Coming in this round.</strong> The panel is being built behind this contract; the
            source is listed now so the data and the queue path can be wired once.
          </div>
        </div>
      </div>
    </Panel>
  );
}

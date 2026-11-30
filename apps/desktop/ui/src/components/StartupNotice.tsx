/**
 * The explicit recovery for a startup check that could not complete.
 *
 * The watch's saved pairing and every cached screen stay untouched. The only actions are the ones
 * the status names: retry the one non-destructive check, or open Connect to pair again.
 */

import { Link } from "react-router-dom";

import type { StartupStatus } from "../data/types";
import { startupNotice } from "../lib/startup";

export function StartupNotice({
  startup,
  hasWatch,
  onRetry,
  retrying,
}: {
  startup: StartupStatus | null | undefined;
  hasWatch: boolean;
  onRetry: () => void;
  retrying: boolean;
}) {
  const notice = startupNotice(startup, hasWatch);
  if (!notice) return null;
  return (
    <div className={`notice notice-${notice.tone} startup-notice`} role="status">
      <div>
        <strong>{notice.title}.</strong> {notice.message}
        <div className="inline" style={{ marginTop: 10 }}>
          {notice.action === "retry" ? (
            <>
              <button
                type="button"
                className="btn btn-sm"
                onClick={onRetry}
                disabled={retrying}
              >
                {retrying ? "Checking…" : "Try the check again"}
              </button>
              <Link className="btn btn-sm" to="/connect">
                Connect a watch
              </Link>
            </>
          ) : (
            <Link className="btn btn-sm" to="/connect">
              Pair the watch
            </Link>
          )}
          <Link className="btn btn-sm" to="/app-settings">
            Startup settings
          </Link>
        </div>
      </div>
    </div>
  );
}

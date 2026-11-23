/**
 * The stale-pairing notice: a plain sentence and the one action that fixes it.
 *
 * Shown when a sync or an upload ends with `StoredCredentialRejected` (a watch that no longer
 * holds this Mac's token, usually after Huawei Health on the phone reconnected). Pairing is the
 * only repair, so the button opens the Connect screen where `pair` already backs up the old record
 * and rebinds. Reused by the sync dialog and the music screen so both say the same thing.
 */

import { Link } from "react-router-dom";

import { STALE_PAIRING_MESSAGE } from "../lib/stale-pairing";

export function StalePairingNotice({ onClose }: { onClose?: () => void }) {
  return (
    <div className="notice notice-warning" role="alert">
      <div>
        <p className="note-text" style={{ margin: 0 }}>
          {STALE_PAIRING_MESSAGE}
        </p>
        <div style={{ marginTop: 10 }}>
          <Link className="btn btn-sm" to="/connect" onClick={onClose}>
            Pair again
          </Link>
        </div>
      </div>
    </div>
  );
}

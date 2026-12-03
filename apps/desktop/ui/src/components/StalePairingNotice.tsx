/**
 * The stale-pairing notice: a plain sentence and the one action that fixes it.
 *
 * Shown when a sync or an upload ends with `StoredCredentialRejected`: the watch explicitly
 * refused the token this computer stored. Pairing is the only repair, so the button opens the Connect
 * screen with `?repair=1`, which opens its confirmation dialog on arrival; `pair` already backs up
 * the old record and rebinds. Reused by the sync dialog and the music screen so both say the same
 * thing; the notice does not guess why the token was lost.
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
          <Link className="btn btn-sm" to="/connect?repair=1" onClick={onClose}>
            Pair again
          </Link>
        </div>
      </div>
    </div>
  );
}

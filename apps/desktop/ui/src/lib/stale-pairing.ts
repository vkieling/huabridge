/**
 * The plain-language form of `ConnectError::StoredCredentialRejected`.
 *
 * The session reports that error as one string ("The watch no longer accepts this computer's
 * stored pairing (it was probably reset, or Huawei Health on your phone reconnected)…"). The
 * screens match its stable phrase rather than the whole sentence, so the CLI guidance in the tail
 * can change without breaking the notice. A sync reports the same string as the area error/note;
 * an upload reports it inside `MusicUploadError::Connect`.
 */
export const STORED_CREDENTIAL_REJECTED_PHRASE =
  "no longer accepts this computer's stored pairing";

/** What the user reads instead of the session's technical guidance. */
export const STALE_PAIRING_MESSAGE =
  "The watch no longer trusts this Mac. This happens when your phone's Huawei Health takes the watch back. Pair again to continue.";

/** True when `message` is the session's stale-pairing rejection. */
export function isStalePairingMessage(message: string | null | undefined): boolean {
  return typeof message === "string" && message.includes(STORED_CREDENTIAL_REJECTED_PHRASE);
}

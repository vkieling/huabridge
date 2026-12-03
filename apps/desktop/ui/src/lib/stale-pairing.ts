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

/**
 * What the user reads instead of the session's technical guidance.
 *
 * The rejected credential is the evidence; the reason is not identified. Say that the saved
 * pairing is no longer accepted and that pairing repairs it, without naming a cause the app cannot
 * prove.
 */
export const STALE_PAIRING_MESSAGE =
  "The watch no longer accepts the saved pairing from this computer. It may have been reset or paired with another device since. Pair again to continue.";

/** True when `message` is the session's stale-pairing rejection. */
export function isStalePairingMessage(message: string | null | undefined): boolean {
  return typeof message === "string" && message.includes(STORED_CREDENTIAL_REJECTED_PHRASE);
}

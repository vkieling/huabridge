/**
 * One public music link dropped anywhere on the Music screen.
 *
 * The browser hands a drop over as a `DataTransfer`: a URI list, plain text, HTML and, for files,
 * a `FileList`. Only the two text forms are read here, never `text/html`; exactly one URI list entry
 * (comments ignored) or one whitespace-free plain-text value is accepted. The provider URL checks
 * stay the authority on what a source can read, so dropping a link never starts a read, a download
 * or a watch connection: it only prefills the field on the tab the link belongs to.
 *
 * `useDroppedLink` is the other half. Each provider panel calls it while it is mounted; a new drop
 * is consumed once. If that panel is already reading or downloading, the drop is reported as
 * blocked and is not applied later, so an in-flight result can never be shown beside a new URL.
 */

import { useEffect, useRef } from "react";
import type { RefObject } from "react";

import type { MusicTab } from "./tab-state";
import { checkAppleMusicUrl } from "./appleMusic/logic";
import { checkSpotifyUrl } from "./spotify/logic";
import { checkPlaylistUrl } from "./youtube/logic";

/** The three tabs that own a public URL field. */
export type MusicLinkTab = Extract<MusicTab, "youtube" | "spotify" | "apple-music">;

/** A link the screen accepted and routed to its tab. `nonce` makes a repeated drop observable. */
export interface DroppedMusicLink {
  tab: MusicLinkTab;
  url: string;
  nonce: number;
}

/** What the target panel did with a dropped link. */
export type DroppedLinkOutcome =
  | { tab: MusicLinkTab; status: "applied" }
  | { tab: MusicLinkTab; status: "blocked"; message: string };

export const DROP_EMPTY_MESSAGE = "That drop did not contain a link.";
export const DROP_MULTIPLE_MESSAGE = "Drop exactly one link at a time.";
export const DROP_FILES_MESSAGE =
  "Files and folders cannot be dropped here. Drop a music link instead.";
export const DROP_HTML_MESSAGE = "Drop a link, not page content.";
export const DROP_PROTOCOL_MESSAGE =
  "That link uses a protocol this screen does not accept. Drop an https link.";
export const DROP_CREDENTIALS_MESSAGE =
  "That link contains a username or password. Drop the public link without credentials.";
export const DROP_CHARACTERS_MESSAGE =
  "That link contains spaces or control characters. Drop the clean link instead.";
export const DROP_UNSUPPORTED_MESSAGE =
  "That link is not one this screen can read. Drop one public YouTube, Spotify or Apple Music link.";
export const DROP_BUSY_MESSAGE =
  "Wait for the current read to finish, then drop the link again.";

/** The only drop effects this screen can honestly offer. */
export type MusicDropEffect = "copy" | "link" | "none";

/**
 * The drop effect to advertise for a drag's `effectAllowed`.
 *
 * Prefer `copy` when the source allows it, use `link` when the source is link-only, and never
 * assign an effect the source excluded. `copy` is the safe default because a public link is copied
 * into the field; `link` is the honest alternative for link-only drags. A move-only drag gets
 * `none`, so the browser never thinks this screen will move the source.
 */
export function preferredDropEffect(
  effectAllowed: string | null | undefined,
): MusicDropEffect {
  switch ((effectAllowed ?? "").toLowerCase()) {
    case "link":
    case "linkmove":
      return "link";
    case "copy":
    case "copylink":
    case "copymove":
    case "all":
    case "uninitialized":
    case "":
      return "copy";
    default:
      return "none";
  }
}

/** The small part of `DataTransfer` the parser needs; tests and browsers both fit this shape. */
export interface DropData {
  types?: ArrayLike<string> | null;
  files?: { length: number } | null;
  getData?: (format: string) => string;
}

export type MusicLinkDropResult =
  | { ok: true; tab: MusicLinkTab; url: string }
  | { ok: false; message: string };

function refused(message: string): MusicLinkDropResult {
  return { ok: false, message };
}

function typesOf(data: DropData): string[] {
  if (data.types === null || data.types === undefined) return [];
  try {
    return Array.from(data.types);
  } catch {
    return [];
  }
}

function hasType(types: readonly string[], wanted: string): boolean {
  return types.some((type) => type.toLowerCase() === wanted);
}

function readData(data: DropData, type: string): string {
  if (data.getData === undefined) return "";
  try {
    return data.getData(type);
  } catch {
    // A webview can throw when a format is not available; that is an empty drop, not a crash.
    return "";
  }
}

/** RFC 2483 style lines: comments start with `#`, blank lines are skipped. */
function uriListEntries(text: string): string[] {
  return text.split(/\r\n|\r|\n/).filter((line) => {
    const trimmed = line.trim();
    return trimmed !== "" && !trimmed.startsWith("#");
  });
}

/**
 * One plain-text value, without surrounding whitespace.
 *
 * A newline or another space means the clipboard held more than one token; the parser refuses it
 * rather than guessing which URL the user meant.
 */
function plainTextEntry(text: string): string | null {
  const value = text.trim();
  if (value === "" || /\s/.test(value)) return null;
  return value;
}

/**
 * Reject characters a URL parser would silently strip or normalize.
 *
 * Browsers remove tabs and newlines from a URL and may turn some spaces into escapes; accepting the
 * normalized form would make the field differ from what the user dropped. The check runs on the raw
 * entry before `new URL`.
 */
function hasUnsafeUrlCharacters(value: string): boolean {
  for (const character of value) {
    const code = character.charCodeAt(0);
    if (/\s/.test(character) || code < 0x20 || (code >= 0x7f && code <= 0x9f)) {
      return true;
    }
  }
  return false;
}

/**
 * Classifies one URL with the provider checks.
 *
 * All three providers require `https://`; checking the scheme first keeps `javascript:`, `file:`,
 * `data:` and ordinary `http:` links away from every provider path. Credentials are refused here
 * rather than trusting a provider validator to notice after URL normalization.
 */
function classifyUrl(raw: string): MusicLinkDropResult {
  if (hasUnsafeUrlCharacters(raw)) return refused(DROP_CHARACTERS_MESSAGE);

  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    return refused(DROP_UNSUPPORTED_MESSAGE);
  }
  if (parsed.username !== "" || parsed.password !== "") {
    return refused(DROP_CREDENTIALS_MESSAGE);
  }
  if (parsed.protocol !== "https:") return refused(DROP_PROTOCOL_MESSAGE);

  const youtube = checkPlaylistUrl(raw);
  if (youtube.ok) return { ok: true, tab: "youtube", url: youtube.url };

  const spotify = checkSpotifyUrl(raw);
  if (spotify.ok) return { ok: true, tab: "spotify", url: spotify.url };

  const appleMusic = checkAppleMusicUrl(raw);
  if (appleMusic.ok) return { ok: true, tab: "apple-music", url: appleMusic.url };

  return refused(DROP_UNSUPPORTED_MESSAGE);
}

/**
 * Reads one supported provider link from a drop.
 *
 * `text/uri-list` wins whenever its raw value is nonempty. A nonempty list with only comments or
 * blank lines is refused as empty; it does not fall through to plain text. Plain text is only the
 * fallback when the URI-list format is missing or its raw value is empty/whitespace. Files always
 * refuse, even when the same drop also carries a URI list, because the gesture was "drop this file".
 * HTML is never parsed; it only produces an explanatory refusal when it is the sole payload.
 */
export function parseMusicLinkDrop(data: DropData | null | undefined): MusicLinkDropResult {
  if (data === null || data === undefined) return refused(DROP_EMPTY_MESSAGE);

  const types = typesOf(data);
  if ((data.files?.length ?? 0) > 0 || hasType(types, "files")) {
    return refused(DROP_FILES_MESSAGE);
  }

  const uriList = readData(data, "text/uri-list");
  if (uriList.trim() !== "") {
    const uriEntries = uriListEntries(uriList);
    if (uriEntries.length === 0) return refused(DROP_EMPTY_MESSAGE);
    if (uriEntries.length > 1) return refused(DROP_MULTIPLE_MESSAGE);
    return classifyUrl(uriEntries[0]);
  }

  const plain = readData(data, "text/plain");
  if (plain.trim() !== "") {
    const raw = plainTextEntry(plain);
    if (raw === null) return refused(DROP_MULTIPLE_MESSAGE);
    return classifyUrl(raw);
  }

  return refused(hasType(types, "text/html") ? DROP_HTML_MESSAGE : DROP_EMPTY_MESSAGE);
}

/** What a mounted provider panel gives `useDroppedLink`. */
export interface DroppedLinkOptions {
  /** The latest drop from the screen; `null` before the first one. */
  intent: DroppedMusicLink | null | undefined;
  /** The tab this panel owns. */
  tab: MusicLinkTab;
  /** True while a read or download owns this panel, so a drop must not replace its URL. */
  disabled: boolean;
  /** Applies the URL to the field; the hook focuses `field` when it is mounted and enabled. */
  apply: (url: string) => void;
  /** The URL input. It may mount later, after a notice or tool check, so focus waits for it. */
  field?: RefObject<HTMLInputElement | null>;
  /** Reports an applied or blocked drop so the screen can announce the outcome. */
  onOutcome?: (outcome: DroppedLinkOutcome) => void;
}

/**
 * Consumes a dropped link once per nonce, never on a later busy-state change.
 *
 * A new drop is consumed at the moment it arrives. If the panel is then reading or downloading it
 * is reported as blocked and is not applied afterwards; that is what keeps an old result from
 * pairing with a new URL. Later renders may rerun `apply`/`disabled` checks, but the nonce guard
 * makes them harmless.
 */
export function useDroppedLink({
  intent,
  tab,
  disabled,
  apply,
  field,
  onOutcome,
}: DroppedLinkOptions): void {
  const consumed = useRef<number | null>(null);
  const focusPending = useRef(false);

  useEffect(() => {
    if (intent === null || intent === undefined || intent.tab !== tab) return;
    if (consumed.current === intent.nonce) return;
    consumed.current = intent.nonce;

    if (disabled) {
      onOutcome?.({
        tab,
        status: "blocked",
        message: DROP_BUSY_MESSAGE,
      });
      return;
    }

    apply(intent.url);
    focusPending.current = true;
    field?.current?.focus();
    onOutcome?.({ tab, status: "applied" });
  }, [intent, tab, disabled, apply, field, onOutcome]);

  // A notice or tool check can leave the field unmounted when the drop arrives. Focus it as soon
  // as it exists and is enabled instead of consuming the drop without moving the caret.
  useEffect(() => {
    if (!focusPending.current) return;
    const input = field?.current;
    if (input === null || input === undefined || input.disabled) return;
    input.focus();
    focusPending.current = false;
  });
}

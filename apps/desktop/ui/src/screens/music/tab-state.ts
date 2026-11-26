/**
 * URL state for the Music screen's top-level tabs.
 *
 * One tab per source plus On watch and Transfers. The tab lives in the query string
 * (`?tab=files`, `?tab=pocket-casts`) so a reload or a link from elsewhere lands on the same view.
 * The default On watch tab carries no parameter, which keeps `/music` clean and means an unknown
 * value falls back to it instead of an empty screen. `?tab=watch` and `?tab=library` are accepted
 * as aliases for it.
 *
 * The Add music tab and its `?source=` rail were removed. `?tab=add&source=X` still opens source X
 * (`files` when X is missing or unknown) and the screen rewrites the URL with `replace: true` so
 * old links keep working without leaving the removed parameters behind.
 */

export type MusicTab =
  | "library"
  | "files"
  | "pocket-casts"
  | "youtube"
  | "spotify"
  | "apple-music"
  | "transfers";

export interface MusicTabOption {
  value: MusicTab;
  label: string;
  /** Visible but not selectable: the tab still renders when a URL names it. */
  disabled?: boolean;
}

export const MUSIC_TAB_OPTIONS: MusicTabOption[] = [
  { value: "library", label: "On watch" },
  { value: "files", label: "Files" },
  { value: "pocket-casts", label: "Pocket Casts" },
  { value: "youtube", label: "YouTube & Music" },
  { value: "spotify", label: "Spotify" },
  { value: "apple-music", label: "Apple Music" },
  { value: "transfers", label: "Transfers" },
];

function isMusicTab(value: string | null): value is MusicTab {
  return value !== null && MUSIC_TAB_OPTIONS.some((option) => option.value === value);
}

/** The source a legacy `?source=` named, or Files for a missing or unknown value. */
export function legacySourceTab(source: string | null): MusicTab {
  switch (source) {
    case "files":
    case "pocket-casts":
    case "youtube":
    case "spotify":
    case "apple-music":
      return source;
    default:
      return "files";
  }
}

/**
 * The tab a query string names.
 *
 * Priority: an explicit tab, then the removed Add music pair (`?tab=add&source=`), then the
 * mock-only `?youtube=` screenshot state. `?youtube=send` belongs to Transfers because the send
 * dialog moved to the library there; every other value is a YouTube panel state.
 */
export function musicTabFromSearch(search: URLSearchParams): MusicTab {
  const explicit = search.get("tab");
  if (explicit === "add") return legacySourceTab(search.get("source"));
  if (explicit === "watch") return "library";
  if (isMusicTab(explicit)) return explicit;

  const spotify = search.get("spotify");
  if (spotify !== null && spotify !== "") {
    return spotify === "library" ? "transfers" : "spotify";
  }

  const apple = search.get("apple");
  if (apple !== null && apple !== "") {
    return apple === "library" ? "transfers" : "apple-music";
  }

  const youtube = search.get("youtube");
  if (youtube !== null && youtube !== "") return youtube === "send" ? "transfers" : "youtube";
  return "library";
}

/** The parameters for a tab change, dropping the removed source parameter. */
export function searchWithTab(search: URLSearchParams, tab: MusicTab): URLSearchParams {
  const next = new URLSearchParams(search);
  next.delete("source");
  if (tab === "library") next.delete("tab");
  else next.set("tab", tab);
  return next;
}

/**
 * The cleaned parameters for a legacy `?tab=add` URL, or `null` when nothing needs rewriting.
 *
 * The screen applies the result with `replace: true`: Back does not return to the removed tab, and
 * the parameter disappears once the mapped tab is open.
 */
export function legacyMusicSearch(search: URLSearchParams): URLSearchParams | null {
  if (search.get("tab") !== "add") return null;
  return searchWithTab(search, musicTabFromSearch(search));
}

/**
 * Roving-tabindex keyboard movement for an accessible tablist: arrows wrap, Home/End jump.
 *
 * Returns `null` for keys the tablist does not handle, so the caller leaves them to the browser.
 */
export function tabIndexForKey(key: string, current: number, count: number): number | null {
  if (count <= 0) return null;
  switch (key) {
    case "ArrowRight":
      return (current + 1) % count;
    case "ArrowLeft":
      return (current - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/**
 * The tab an arrow/Home/End key moves to, skipping disabled entries such as Spotify.
 *
 * A disabled tab can still be the current one when a URL names it, so the search starts from its
 * place in the full list and lands on the next selectable neighbour.
 */
export function nextMusicTab(
  current: MusicTab,
  key: string,
  options: MusicTabOption[] = MUSIC_TAB_OPTIONS,
): MusicTab | null {
  const enabled = options.filter((option) => !option.disabled);
  if (enabled.length === 0) return null;

  const enabledIndex = enabled.findIndex((option) => option.value === current);
  if (enabledIndex >= 0) {
    const next = tabIndexForKey(key, enabledIndex, enabled.length);
    return next === null ? null : enabled[next].value;
  }

  const fullIndex = options.findIndex((option) => option.value === current);
  if (fullIndex < 0) return null;
  if (key === "Home") return enabled[0].value;
  if (key === "End") return enabled[enabled.length - 1].value;
  if (key !== "ArrowRight" && key !== "ArrowLeft") return null;
  if (key === "ArrowRight") {
    return (
      options.slice(fullIndex + 1).find((option) => !option.disabled)?.value ??
      enabled[0].value
    );
  }
  return (
    options
      .slice(0, fullIndex)
      .reverse()
      .find((option) => !option.disabled)?.value ?? enabled[enabled.length - 1].value
  );
}

/**
 * URL state for the Music screen's two tabs and the Add music source list.
 *
 * The tab lives in the query string (`?tab=add`, `?tab=add&source=spotify`) so a reload or a link
 * from elsewhere lands on the same view. The default On watch tab carries no parameter, which keeps
 * `/music` clean and means an unknown value falls back to it instead of an empty screen.
 */

export type MusicTab = "library" | "add";

export const MUSIC_TAB_OPTIONS: { value: MusicTab; label: string }[] = [
  { value: "library", label: "On watch" },
  { value: "add", label: "Add music" },
];

export function musicTabFromParam(value: string | null): MusicTab {
  return value === "add" ? "add" : "library";
}

/** The parameters for a tab change, preserving any other state such as the chosen source. */
export function searchWithTab(search: URLSearchParams, tab: MusicTab): URLSearchParams {
  const next = new URLSearchParams(search);
  if (tab === "library") next.delete("tab");
  else next.set("tab", "add");
  return next;
}

/** The parameters for selecting a source inside Add music. */
export function searchWithSource(search: URLSearchParams, sourceId: string): URLSearchParams {
  const next = new URLSearchParams(search);
  next.set("tab", "add");
  next.set("source", sourceId);
  return next;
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

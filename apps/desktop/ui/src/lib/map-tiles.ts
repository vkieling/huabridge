/**
 * What the route map is allowed to request, and how the provider is named.
 *
 * The default is OpenStreetMap's standard raster service. Anything else is a custom tile URL the
 * user typed in Settings: this module never calls it OpenStreetMap, because the app cannot know
 * who runs that host or what its attribution and privacy terms are. The checks here run before a
 * URL reaches MapLibre, so a malformed or non-HTTPS URL never becomes a request.
 */

/** The exact default the OSM tile usage policy names; keep it switchable, not hard-wired. */
export const OSM_TILE_URL = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
export const OSM_COPYRIGHT_URL = "https://www.openstreetmap.org/copyright";
export const OSM_FIX_THE_MAP_URL = "https://www.openstreetmap.org/fixthemap";

export type TileProvider =
  | {
      kind: "osm";
      label: "OpenStreetMap";
      host: string;
      attribution: string;
    }
  | {
      kind: "custom";
      label: "Custom tile server";
      host: string;
      attribution: string;
    }
  | {
      kind: "invalid";
      label: "Tile URL not usable";
      host: string | null;
      reason: string;
    };

/** Placeholders MapLibre fills for a raster tile. */
const REQUIRED_PLACEHOLDERS = ["{z}", "{x}", "{y}"] as const;

function escapeHtml(value: string): string {
  return value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

function parse(raw: string | null | undefined): URL | null {
  if (raw === null || raw === undefined) return null;
  const trimmed = raw.trim();
  if (trimmed.length === 0) return null;
  try {
    return new URL(trimmed);
  } catch {
    return null;
  }
}

function isLocalHost(host: string): boolean {
  return host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host === "::1";
}

/**
 * Why this URL cannot be used, or `null` when it can.
 *
 * A remote tile URL must be HTTPS: the request itself would otherwise reveal the map area in
 * clear text. `http://` is accepted only for a loopback server, which never leaves the machine.
 */
export function tileUrlProblem(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim() ?? "";
  if (trimmed.length === 0) return "The tile URL is empty.";
  const url = parse(trimmed);
  if (!url) return "The tile URL is not a valid URL.";
  if (url.protocol !== "https:" && url.protocol !== "http:") {
    return "The tile URL must use https:// (http:// is accepted only for localhost).";
  }
  if (url.protocol === "http:" && !isLocalHost(url.hostname)) {
    return "The tile URL must use https:// so the requested map area is not sent unencrypted.";
  }
  if (url.username.length > 0 || url.password.length > 0) {
    return "Remove the username or password from the tile URL.";
  }
  const missing = REQUIRED_PLACEHOLDERS.filter((placeholder) => !trimmed.includes(placeholder));
  if (missing.length > 0) {
    return `The tile URL needs ${REQUIRED_PLACEHOLDERS.join(", ")} placeholders (missing ${missing.join(", ")}).`;
  }
  return null;
}

/** The host MapLibre would contact, when the URL parses at all. */
export function tileHost(raw: string | null | undefined): string | null {
  const url = parse(raw);
  return url?.host ?? null;
}

/**
 * Name the provider from the URL alone.
 *
 * Only the exact OSM host is called OpenStreetMap. A custom host gets its host shown and a
 * neutral attribution; claiming OSM for it would be false and could break that provider's terms.
 */
export function describeTileProvider(raw: string | null | undefined): TileProvider {
  const reason = tileUrlProblem(raw);
  if (reason !== null) {
    return { kind: "invalid", label: "Tile URL not usable", host: tileHost(raw), reason };
  }
  const url = parse(raw);
  // `tileUrlProblem` already rejected an unparsable URL, so this is only for the type checker.
  if (!url) return { kind: "invalid", label: "Tile URL not usable", host: null, reason: "The tile URL is not a valid URL." };

  if (url.protocol === "https:" && url.hostname === "tile.openstreetmap.org") {
    return {
      kind: "osm",
      label: "OpenStreetMap",
      host: url.host,
      attribution: `© <a href="${OSM_COPYRIGHT_URL}" target="_blank" rel="noopener noreferrer">OpenStreetMap</a> contributors`,
    };
  }

  const host = escapeHtml(url.host);
  return {
    kind: "custom",
    label: "Custom tile server",
    host: url.host,
    attribution: `Custom tiles from ${host}`,
  };
}

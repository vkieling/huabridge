/**
 * A fixed 40 px cover for one list row.
 *
 * The image is decorative: `alt=""` and the wrapper is `aria-hidden`, so a screen reader keeps the
 * row's title and artist as the only content. It is lazy, sends no referrer and keeps its size
 * whether the image loads, is missing or fails, so a row never shifts.
 *
 * Every provider URL is validated in Rust before it reaches this component. A missing value, or an
 * image that fails to load on this computer, falls back to the source's existing tab icon.
 */

import { useState } from "react";

import { MusicTabIcon } from "./MusicTabIcon";
import type { MusicTab } from "./tab-state";

/** The square edge in pixels; the CSS fixes the same size. */
export const ROW_THUMBNAIL_SIZE = 40;

export function RowThumbnail({
  src,
  source,
}: {
  /** Validated public cover URL, or `null` when the source did not report one. */
  src: string | null | undefined;
  /** The source's tab, whose icon is the fallback. */
  source: MusicTab;
}) {
  const [failed, setFailed] = useState(false);
  const showImage = typeof src === "string" && src !== "" && !failed;

  return (
    <span className="row-thumb" aria-hidden="true">
      {showImage ? (
        <img
          className="row-thumb-image"
          src={src}
          alt=""
          width={ROW_THUMBNAIL_SIZE}
          height={ROW_THUMBNAIL_SIZE}
          loading="lazy"
          referrerPolicy="no-referrer"
          decoding="async"
          onError={() => setFailed(true)}
        />
      ) : (
        <span className="row-thumb-fallback" data-source={source}>
          <MusicTabIcon tab={source} size={20} />
        </span>
      )}
    </span>
  );
}

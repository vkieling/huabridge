/**
 * The watch thumbnail in the sidebar identity block.
 *
 * `WatchArt` is a local catalog drawing, never a photograph and never a remote URL. The Watch Fit 4
 * entry is a hand-drawn vector silhouette of that model's tall rounded case, its single side button
 * and its strap; it is marked `data-illustration` and the catalog calls it an illustration. Every
 * other model gets the generic outline, so the presence of a model-specific drawing never implies
 * this build supports that model.
 *
 * Both drawings use `currentColor` only, so the theme decides the contrast and there is no light-
 * or dark-only fill. No third-party asset, licence or attribution is bundled.
 */

import type { WatchModelKey } from "../lib/watch-art";

interface WatchArtProps {
  /** Which catalog row to draw. */
  model: WatchModelKey;
  /** Square edge in pixels. */
  size?: number;
}

/**
 * The Fit 4 illustration: 1.82-inch tall rounded case, slim bezel, one right-side button and a
 * fluoroelastomer strap. The face is a small time mark rather than brand text.
 */
function Fit4Illustration({ size = 28 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={Math.round(size * 1.2)}
      viewBox="0 0 40 48"
      fill="none"
      aria-hidden
      focusable={false}
      data-illustration="watch-fit-4"
    >
      {/* Strap: narrows into the case lugs at both ends. */}
      <path
        d="M14.4 2.2h11.2l1.1 7H13.3Z"
        fill="currentColor"
        fillOpacity="0.12"
        stroke="currentColor"
        strokeWidth="1.1"
        strokeLinejoin="round"
      />
      <path
        d="M13.3 38.8h13.4l-1.1 7H14.4Z"
        fill="currentColor"
        fillOpacity="0.12"
        stroke="currentColor"
        strokeWidth="1.1"
        strokeLinejoin="round"
      />
      <path d="M16 5.4h8" stroke="currentColor" strokeOpacity="0.45" strokeWidth="1" />
      <path d="M16 42.6h8" stroke="currentColor" strokeOpacity="0.45" strokeWidth="1" />

      {/* Case and screen. */}
      <rect
        x="7.3"
        y="8.4"
        width="25.4"
        height="31.2"
        rx="8.6"
        fill="currentColor"
        fillOpacity="0.08"
        stroke="currentColor"
        strokeWidth="1.3"
      />
      <rect
        x="10.2"
        y="11.4"
        width="19.6"
        height="25.2"
        rx="5.6"
        fill="currentColor"
        fillOpacity="0.12"
        stroke="currentColor"
        strokeWidth="0.9"
      />

      {/* Face: a digital time and a small activity arc. */}
      <text
        x="20"
        y="23.6"
        textAnchor="middle"
        fontSize="6.2"
        fontWeight="600"
        fill="currentColor"
        style={{ fontFamily: "inherit" }}
      >
        10:08
      </text>
      <path
        d="M14.6 28.3a6 6 0 0 1 10.8 0"
        stroke="currentColor"
        strokeOpacity="0.55"
        strokeWidth="1.2"
        strokeLinecap="round"
      />
      <path d="M16 32h8" stroke="currentColor" strokeOpacity="0.45" strokeWidth="1" />

      {/* The Fit 4's single side button. */}
      <rect x="32.4" y="19.8" width="1.9" height="6.4" rx="0.95" fill="currentColor" />
    </svg>
  );
}

/** The generic mark for every model without a verified specific drawing. */
function GenericWatchArt({ size = 28 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={Math.round(size * 1.2)}
      viewBox="0 0 40 48"
      fill="none"
      aria-hidden
      focusable={false}
      data-illustration="generic"
    >
      <rect
        x="9.5"
        y="9"
        width="21"
        height="30"
        rx="7.5"
        stroke="currentColor"
        strokeWidth="1.5"
        fill="currentColor"
        fillOpacity="0.06"
      />
      <rect x="12.5" y="12.5" width="15" height="23" rx="4.5" fill="currentColor" fillOpacity="0.1" />
      <path
        d="M14.5 9V2.5h11V9M14.5 39v6.5h11V39"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** The catalog drawing for one model key. */
export function WatchArt({ model, size = 28 }: WatchArtProps) {
  return model === "watch-fit-4" ? (
    <Fit4Illustration size={size} />
  ) : (
    <GenericWatchArt size={size} />
  );
}

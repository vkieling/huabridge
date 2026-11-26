/**
 * The watch thumbnail in the sidebar identity block.
 *
 * `WatchArt` is a local catalog drawing, never a photograph and never a remote URL. Each Fit
 * family entry is a hand-drawn vector silhouette of that model's rounded case, its right-side
 * controls, its bezel and its strap; every drawing is marked `data-illustration` and the catalog
 * calls it an illustration. The family outline covers a Fit id this build has no drawing for, and
 * every other model gets the generic outline, so a drawing never implies this build supports or
 * verified that model.
 *
 * All drawings use `currentColor` only, so the theme decides the contrast and there is no light-
 * or dark-only fill. No third-party asset, licence or attribution is bundled.
 */

import type { ReactNode } from "react";

import type { WatchModelKey } from "../lib/watch-art";

interface WatchArtProps {
  /** Which catalog row to draw. */
  model: WatchModelKey;
  /** Square edge in pixels. */
  size?: number;
}

/** Shared SVG frame: square width, the catalog's 5:6 aspect, model-specific `data-illustration`. */
function Frame({
  model,
  size = 28,
  children,
}: {
  model: WatchModelKey;
  size?: number;
  children: ReactNode;
}) {
  return (
    <svg
      width={size}
      height={Math.round(size * 1.2)}
      viewBox="0 0 40 48"
      fill="none"
      aria-hidden
      focusable={false}
      data-illustration={model}
    >
      {children}
    </svg>
  );
}

/** The strap lugs and band every Fit family drawing shares. */
function FitStrap() {
  return (
    <>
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
    </>
  );
}

/** A digital time and a small activity arc, the shared face motif. */
function FitFace({ time = "10:08", arcY = 28.3 }: { time?: string; arcY?: number }) {
  return (
    <>
      <text
        x="20"
        y="23.6"
        textAnchor="middle"
        fontSize="6.2"
        fontWeight="600"
        fill="currentColor"
        style={{ fontFamily: "inherit" }}
      >
        {time}
      </text>
      <path
        d={`M14.6 ${arcY}a6 6 0 0 1 10.8 0`}
        stroke="currentColor"
        strokeOpacity="0.55"
        strokeWidth="1.2"
        strokeLinecap="round"
      />
      <path d="M16 32h8" stroke="currentColor" strokeOpacity="0.45" strokeWidth="1" />
    </>
  );
}

/**
 * The Fit 4 illustration: the verified development watch. Tall rounded case, slim bezel, one
 * right-side button and a fluoroelastomer strap.
 */
function Fit4Illustration({ size = 28 }: { size?: number }) {
  return (
    <Frame model="watch-fit-4" size={size}>
      <FitStrap />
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
      <FitFace />
      <rect x="32.4" y="19.8" width="1.9" height="6.4" rx="0.95" fill="currentColor" />
    </Frame>
  );
}

/**
 * The Fit 3: a squarer case than the Fit 4, a rotating crown and a separate function button.
 */
function Fit3Illustration({ size = 28 }: { size?: number }) {
  return (
    <Frame model="watch-fit-3" size={size}>
      <FitStrap />
      <rect
        x="7.2"
        y="8.3"
        width="25.6"
        height="31.4"
        rx="7.6"
        fill="currentColor"
        fillOpacity="0.08"
        stroke="currentColor"
        strokeWidth="1.3"
      />
      <rect
        x="10.7"
        y="11.8"
        width="18.6"
        height="24.4"
        rx="4.8"
        fill="currentColor"
        fillOpacity="0.12"
        stroke="currentColor"
        strokeWidth="0.9"
      />
      <FitFace time="09:41" />
      <rect x="32.3" y="18.2" width="2" height="5" rx="1" fill="currentColor" />
      <rect x="32.3" y="25.4" width="2" height="3.6" rx="1" fill="currentColor" />
    </Frame>
  );
}

/**
 * The Fit 4 Pro: the Fit 4 case with a wider titanium-toned bezel line, a crown and a function
 * button. The extra bezel ring is the illustrated difference for the Pro case.
 */
function Fit4ProIllustration({ size = 28 }: { size?: number }) {
  return (
    <Frame model="watch-fit-4-pro" size={size}>
      <FitStrap />
      <rect
        x="6.9"
        y="8.1"
        width="26.2"
        height="31.8"
        rx="9"
        fill="currentColor"
        fillOpacity="0.1"
        stroke="currentColor"
        strokeWidth="1.4"
      />
      <rect
        x="8.7"
        y="9.9"
        width="22.6"
        height="28.2"
        rx="7.4"
        fill="none"
        stroke="currentColor"
        strokeOpacity="0.5"
        strokeWidth="0.9"
      />
      <rect
        x="11"
        y="12.2"
        width="18"
        height="23.6"
        rx="5.2"
        fill="currentColor"
        fillOpacity="0.12"
        stroke="currentColor"
        strokeWidth="0.9"
      />
      <FitFace time="10:08" arcY={29.5} />
      <rect x="32.7" y="18.4" width="2" height="5.4" rx="1" fill="currentColor" />
      <rect x="32.7" y="25.6" width="2" height="3.8" rx="1" fill="currentColor" />
    </Frame>
  );
}

/**
 * The Fit 5: the thinner-bezel aluminium case, one right-side button and the Fit family face.
 */
function Fit5Illustration({ size = 28 }: { size?: number }) {
  return (
    <Frame model="watch-fit-5" size={size}>
      <FitStrap />
      <rect
        x="7.5"
        y="8.6"
        width="25"
        height="30.8"
        rx="8.4"
        fill="currentColor"
        fillOpacity="0.08"
        stroke="currentColor"
        strokeWidth="1.3"
      />
      <rect
        x="9.8"
        y="10.9"
        width="20.4"
        height="26.2"
        rx="6.2"
        fill="currentColor"
        fillOpacity="0.12"
        stroke="currentColor"
        strokeWidth="0.8"
      />
      <FitFace time="10:08" />
      <rect x="32.4" y="19.4" width="1.9" height="6" rx="0.95" fill="currentColor" />
    </Frame>
  );
}

/**
 * The Fit 5 Pro: the larger 1.92-inch panel, drawn as a slightly taller case with a very thin
 * bezel, a crown and a function button.
 */
function Fit5ProIllustration({ size = 28 }: { size?: number }) {
  return (
    <Frame model="watch-fit-5-pro" size={size}>
      <FitStrap />
      <rect
        x="7"
        y="7.6"
        width="26"
        height="32.8"
        rx="8.8"
        fill="currentColor"
        fillOpacity="0.09"
        stroke="currentColor"
        strokeWidth="1.3"
      />
      <rect
        x="9.3"
        y="10"
        width="21.4"
        height="28"
        rx="6.4"
        fill="currentColor"
        fillOpacity="0.12"
        stroke="currentColor"
        strokeWidth="0.8"
      />
      <FitFace time="10:08" arcY={29.6} />
      <rect x="32.9" y="18.6" width="1.9" height="5.4" rx="0.95" fill="currentColor" />
      <rect x="32.9" y="25.6" width="1.9" height="3.8" rx="0.95" fill="currentColor" />
    </Frame>
  );
}

/** The family outline for a Fit id this build has no specific drawing for. */
function FitFamilyArt({ size = 28 }: { size?: number }) {
  return (
    <Frame model="fit-family" size={size}>
      <FitStrap />
      <rect
        x="8"
        y="8.5"
        width="24"
        height="31"
        rx="8"
        fill="currentColor"
        fillOpacity="0.06"
        stroke="currentColor"
        strokeWidth="1.3"
      />
      <rect
        x="11"
        y="11.5"
        width="18"
        height="25"
        rx="5.4"
        fill="currentColor"
        fillOpacity="0.1"
        stroke="currentColor"
        strokeWidth="0.8"
      />
      <path d="M15 24h10" stroke="currentColor" strokeOpacity="0.45" strokeWidth="1.2" />
      <path d="M17 28h6" stroke="currentColor" strokeOpacity="0.35" strokeWidth="1" />
    </Frame>
  );
}

/** The generic mark for every model outside the Fit family. */
function GenericWatchArt({ size = 28 }: { size?: number }) {
  return (
    <Frame model="generic" size={size}>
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
    </Frame>
  );
}

/** The catalog drawing for one model key. */
export function WatchArt({ model, size = 28 }: WatchArtProps) {
  switch (model) {
    case "watch-fit-3":
      return <Fit3Illustration size={size} />;
    case "watch-fit-4":
      return <Fit4Illustration size={size} />;
    case "watch-fit-4-pro":
      return <Fit4ProIllustration size={size} />;
    case "watch-fit-5":
      return <Fit5Illustration size={size} />;
    case "watch-fit-5-pro":
      return <Fit5ProIllustration size={size} />;
    case "fit-family":
      return <FitFamilyArt size={size} />;
    default:
      return <GenericWatchArt size={size} />;
  }
}

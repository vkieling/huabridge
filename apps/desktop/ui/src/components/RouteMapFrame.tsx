/**
 * The frame every route picture sits in: the SVG sketch, the optional MapLibre canvas, the legend
 * and the controls. Expansion is in-app only — the frame turns into a fixed, near full-window
 * overlay and back without remounting whatever is inside it, so a live MapLibre instance keeps its
 * camera and no second map is created.
 *
 * A failed or tile-less route uses the same frame with only the sketch, so the offline picture can
 * be expanded even when the canvas could not start.
 */

import { useEffect, useRef, useState, type ReactNode } from "react";

import type { GeoPoint } from "../data/types";
import { RouteSketch } from "./RouteSketch";

export function RouteMapFrame({
  route,
  height,
  ariaLabel,
  legend,
  canvas,
  mapControls,
}: {
  route: GeoPoint[];
  height: number;
  ariaLabel: string;
  legend: string;
  /** The MapLibre container, when the canvas is available. */
  canvas?: ReactNode;
  /** Zoom/Fit controls; omitted for the sketch-only fallback. */
  mapControls?: ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  const expandButton = useRef<HTMLButtonElement | null>(null);
  const closeButton = useRef<HTMLButtonElement | null>(null);
  const wasExpanded = useRef(false);

  useEffect(() => {
    if (!expanded) return;
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    closeButton.current?.focus();
    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setExpanded(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      document.body.style.overflow = previousOverflow;
    };
  }, [expanded]);

  useEffect(() => {
    // Return focus to the control that opened the overlay, not to the top of the page.
    if (wasExpanded.current && !expanded) expandButton.current?.focus();
    wasExpanded.current = expanded;
  }, [expanded]);

  return (
    <div
      className={expanded ? "map map-expanded" : "map"}
      style={{ height: expanded ? "auto" : height }}
      role={expanded ? "dialog" : "img"}
      aria-modal={expanded ? true : undefined}
      aria-label={ariaLabel}
    >
      <RouteSketch route={route} />
      {canvas}
      {mapControls ? (
        <div className="map-nav" role="group" aria-label="Map controls">
          {mapControls}
        </div>
      ) : null}
      <div className="map-actions">
        {expanded ? (
          <button ref={closeButton} type="button" className="btn btn-sm" onClick={() => setExpanded(false)}>
            Close map
          </button>
        ) : (
          <button ref={expandButton} type="button" className="btn btn-sm" onClick={() => setExpanded(true)}>
            Expand map
          </button>
        )}
      </div>
      <div className="map-legend">
        <span className="swatch" aria-hidden />
        <span>{legend}</span>
      </div>
    </div>
  );
}

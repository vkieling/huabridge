/**
 * The frame every route picture sits in: the SVG sketch, the optional MapLibre canvas, the legend
 * and the controls. Expansion is in-app only — the frame turns into a fixed, near full-window
 * overlay and back without remounting whatever is inside it, so a live MapLibre instance keeps its
 * camera and no second map is created. A failure only removes the canvas; the frame and its
 * expansion stay mounted.
 *
 * Collapsed it is a labelled region, so the Expand button and map controls keep their button
 * semantics. Expanded it is a modal dialog with a real focus trap and a lock on the app's scroll
 * container (`.sheet-scroll`) as well as the page body.
 */

import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";

import type { GeoPoint, WorkoutSplit } from "../data/types";
import { RouteSketch } from "./RouteSketch";

const FOCUSABLE = 'a[href], button:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function RouteMapFrame({
  route,
  splits = [],
  height,
  ariaLabel,
  routeColor,
  legend,
  canvas,
  mapControls,
}: {
  route: GeoPoint[];
  /** Kilometre splits drawn on both the sketch and the live canvas. */
  splits?: WorkoutSplit[];
  height: number;
  ariaLabel: string;
  /** A CSS token or literal; the sketch and legend swatch inherit it as `--map-route`. */
  routeColor?: string;
  legend: string;
  /** The MapLibre container, when the canvas is available. */
  canvas?: ReactNode;
  /** Zoom/Fit controls; omitted for the sketch-only fallback. */
  mapControls?: ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  const frame = useRef<HTMLDivElement | null>(null);
  const expandButton = useRef<HTMLButtonElement | null>(null);
  const closeButton = useRef<HTMLButtonElement | null>(null);
  const wasExpanded = useRef(false);

  useEffect(() => {
    if (!expanded) return;
    const scrolls = [document.body, document.querySelector(".sheet-scroll")].filter(
      (element): element is HTMLElement => element instanceof HTMLElement,
    );
    const previousOverflow = scrolls.map((element) => element.style.overflow);
    for (const element of scrolls) element.style.overflow = "hidden";
    closeButton.current?.focus();

    const focusable = (): HTMLElement[] => {
      if (!frame.current) return [];
      return Array.from(frame.current.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
        (element) => element.getClientRects().length > 0,
      );
    };

    const onKeyDown = (event: KeyboardEvent): void => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setExpanded(false);
        return;
      }
      if (event.key !== "Tab") return;
      const items = focusable();
      if (items.length === 0) {
        event.preventDefault();
        frame.current?.focus();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement;
      const inside = active instanceof Node && frame.current?.contains(active) === true;
      if (event.shiftKey && (active === first || !inside)) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (active === last || !inside)) {
        event.preventDefault();
        first.focus();
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      scrolls.forEach((element, index) => {
        element.style.overflow = previousOverflow[index];
      });
    };
  }, [expanded]);

  useEffect(() => {
    // Return focus to the control that opened the overlay, not to the top of the page.
    if (wasExpanded.current && !expanded) expandButton.current?.focus();
    wasExpanded.current = expanded;
  }, [expanded]);

  return (
    <div
      ref={frame}
      className={expanded ? "map map-expanded" : "map"}
      style={
        routeColor
          ? ({ height: expanded ? "auto" : height, "--map-route": routeColor } as CSSProperties)
          : { height: expanded ? "auto" : height }
      }
      role={expanded ? "dialog" : "region"}
      aria-modal={expanded ? true : undefined}
      aria-label={expanded ? `${ariaLabel}, expanded` : ariaLabel}
      tabIndex={-1}
    >
      <RouteSketch route={route} splits={splits} />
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

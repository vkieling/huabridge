/**
 * Drop-anywhere link intake for the Music screen.
 *
 * The provider wraps the whole screen, not the app shell: dragging a public music link anywhere on
 * this page shows one neutral hint, and dropping it routes to the tab that can read it. The drop
 * only prefills that tab's field and moves focus there; the user still presses Load, so no request,
 * downloader or watch operation can start by accident.
 *
 * A drop that lands in a portal (the upload/delete dialogs) is outside this wrapper's DOM. The
 * browser event still bubbles through React, so `isInside` refuses it there: a dialog cannot be
 * bypassed by dropping a link on its overlay.
 */

import { createContext, useContext, useEffect, useRef, useState } from "react";
import type { DragEvent, ReactNode } from "react";
import { useSearchParams } from "react-router-dom";

import {
  parseMusicLinkDrop,
  preferredDropEffect,
  type DroppedLinkOutcome,
  type DroppedMusicLink,
} from "./link-drop";
import { findMusicSource } from "./sources";
import { searchWithTab } from "./tab-state";

interface DropFeedback {
  tone: "ok" | "error";
  message: string;
}

interface MusicLinkDropContextValue {
  intent: DroppedMusicLink | null;
  report: (outcome: DroppedLinkOutcome) => void;
}

const MusicLinkDropContext = createContext<MusicLinkDropContextValue | null>(null);

/** The current drop and the outcome reporter; only `Music` and its panels use it. */
export function useMusicLinkDrop(): MusicLinkDropContextValue {
  const value = useContext(MusicLinkDropContext);
  if (value === null) {
    throw new Error("useMusicLinkDrop must be used inside MusicLinkDrop");
  }
  return value;
}

export default function MusicLinkDrop({ children }: { children: ReactNode }) {
  const [search, setSearch] = useSearchParams();
  const [intent, setIntent] = useState<DroppedMusicLink | null>(null);
  const [feedback, setFeedback] = useState<DropFeedback | null>(null);
  const [dragging, setDragging] = useState(false);
  const wrapper = useRef<HTMLDivElement>(null);
  const depth = useRef(0);
  const nextNonce = useRef(0);

  // A drag can leave the window without a matching dragleave (Escape, a drop outside, a browser
  // switch). Reset the hint on those endings too; a drop on the wrapper itself resets earlier.
  useEffect(() => {
    const reset = () => {
      depth.current = 0;
      setDragging(false);
    };
    window.addEventListener("dragend", reset);
    window.addEventListener("drop", reset);
    return () => {
      window.removeEventListener("dragend", reset);
      window.removeEventListener("drop", reset);
    };
  }, []);

  function isInside(target: EventTarget | null): boolean {
    return target instanceof Node && wrapper.current?.contains(target) === true;
  }

  function handleDragEnter(event: DragEvent<HTMLDivElement>) {
    // Portals are outside the wrapper's DOM, so a drag over a dialog shows no hint here.
    if (!isInside(event.target)) return;
    event.preventDefault();
    depth.current += 1;
    setDragging(true);
  }

  function handleDragOver(event: DragEvent<HTMLDivElement>) {
    // Prevent the webview's default "navigate to the dropped URL" even for a drop we refuse.
    event.preventDefault();
    if (isInside(event.target) && event.dataTransfer !== null) {
      // A simultaneous copy + link drag must stay copy: assigning `link` would make the browser
      // withhold the drop. Link-only drags get `link`; anything else gets the honest `none`.
      event.dataTransfer.dropEffect = preferredDropEffect(event.dataTransfer.effectAllowed);
    }
  }

  function handleDragLeave(event: DragEvent<HTMLDivElement>) {
    if (!isInside(event.target)) return;
    depth.current = Math.max(0, depth.current - 1);
    if (depth.current === 0) setDragging(false);
  }

  function report(outcome: DroppedLinkOutcome) {
    if (outcome.status === "blocked") {
      setFeedback({ tone: "error", message: outcome.message });
      return;
    }
    const label = findMusicSource(outcome.tab).label;
    setFeedback({
      tone: "ok",
      message: `${label} link ready. Review it, then choose Load to read it.`,
    });
  }

  function handleDrop(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    event.stopPropagation();
    depth.current = 0;
    setDragging(false);

    // A dialog's portal is outside the wrapper. Refuse silently (but keep the default prevented).
    if (!isInside(event.target)) return;

    const result = parseMusicLinkDrop(event.dataTransfer);
    if (!result.ok) {
      setFeedback({ tone: "error", message: result.message });
      return;
    }

    setFeedback(null);
    setSearch(searchWithTab(search, result.tab), { replace: true });
    nextNonce.current += 1;
    setIntent({ tab: result.tab, url: result.url, nonce: nextNonce.current });
  }

  return (
    <MusicLinkDropContext.Provider value={{ intent, report }}>
      <div
        ref={wrapper}
        className="music-link-drop"
        data-testid="music-link-drop"
        onDragEnter={handleDragEnter}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
      >
        {children}
        {dragging ? (
          <div className="music-drop-hint" aria-hidden="true">
            Drop a YouTube, Spotify or Apple Music link
          </div>
        ) : null}
        {feedback?.tone === "error" ? (
          <div className="music-drop-banner" role="alert">
            <div className="notice notice-warning">{feedback.message}</div>
          </div>
        ) : null}
        <div className="sr-only" role="status" aria-live="polite">
          {feedback?.tone === "ok" ? feedback.message : ""}
        </div>
      </div>
    </MusicLinkDropContext.Provider>
  );
}

/**
 * Accessible tabs without a component-library dependency.
 *
 * `role="tablist"`/`tab`/`tabpanel`, a roving tabindex, and Arrow/Home/End movement. That is more
 * than `components/ui.Segmented` offers, because a segmented control is a filter rather than screen
 * navigation. Only the active panel's content is mounted by the caller, while every panel element
 * stays in the DOM so each tab's `aria-controls` target exists.
 *
 * A disabled option (Spotify) is `aria-disabled` and has no click handler, yet it stays focusable so
 * its reason can be read. Arrow movement and Home/End skip it; a URL may still select it, which
 * renders its panel and its "Coming later" explanation.
 */

import { useRef } from "react";
import type { KeyboardEvent, ReactNode } from "react";

import { MUSIC_TAB_OPTIONS, nextMusicTab } from "./tab-state";
import type { MusicTab } from "./tab-state";
import { MusicTabIcon } from "./MusicTabIcon";

export function MusicTabs({
  value,
  onChange,
  activeCount = 0,
}: {
  value: MusicTab;
  onChange: (tab: MusicTab) => void;
  /** Running plus waiting uploads in the current scope, shown on the Transfers tab. */
  activeCount?: number;
}) {
  const buttons = useRef<Partial<Record<MusicTab, HTMLButtonElement | null>>>({});

  function onKeyDown(event: KeyboardEvent<HTMLButtonElement>) {
    const next = nextMusicTab(value, event.key);
    if (next === null) return;
    event.preventDefault();
    onChange(next);
    buttons.current[next]?.focus();
  }

  return (
    <div className="tabs music-tabs" role="tablist" aria-label="Music view">
      {MUSIC_TAB_OPTIONS.map((option) => {
        const count = option.value === "transfers" ? activeCount : 0;
        return (
          <button
            key={option.value}
            ref={(node) => {
              buttons.current[option.value] = node;
            }}
            type="button"
            role="tab"
            id={`music-tab-${option.value}`}
            aria-controls={`music-panel-${option.value}`}
            aria-selected={option.value === value}
            aria-disabled={option.disabled || undefined}
            title={option.disabled ? "Coming later" : undefined}
            tabIndex={option.value === value ? 0 : -1}
            className="tab"
            onClick={option.disabled ? undefined : () => onChange(option.value)}
            onKeyDown={onKeyDown}
          >
            <MusicTabIcon tab={option.value} />
            <span>
              {option.label}
              {count > 0 ? ` · ${count}` : ""}
            </span>
          </button>
        );
      })}
    </div>
  );
}

export function MusicTabPanel({
  tab,
  active,
  children,
}: {
  tab: MusicTab;
  active: boolean;
  children: ReactNode;
}) {
  return (
    <div
      role="tabpanel"
      className="music-tab-panel"
      id={`music-panel-${tab}`}
      aria-labelledby={`music-tab-${tab}`}
      hidden={!active}
      tabIndex={0}
    >
      {children}
    </div>
  );
}

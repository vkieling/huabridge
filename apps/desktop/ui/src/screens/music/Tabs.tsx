/**
 * Accessible tabs without a component-library dependency.
 *
 * `role="tablist"`/`tab`/`tabpanel`, a roving tabindex, and Arrow/Home/End movement. That is more
 * than `components/ui.Segmented` offers, because a segmented control is a filter rather than screen
 * navigation. Only the active panel is rendered; the caller owns its content.
 */

import { useRef } from "react";
import type { KeyboardEvent, ReactNode } from "react";

import { MUSIC_TAB_OPTIONS, tabIndexForKey } from "./tab-state";
import type { MusicTab } from "./tab-state";

export function MusicTabs({
  value,
  onChange,
}: {
  value: MusicTab;
  onChange: (tab: MusicTab) => void;
}) {
  const buttons = useRef<Partial<Record<MusicTab, HTMLButtonElement | null>>>({});

  function onKeyDown(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    const nextIndex = tabIndexForKey(event.key, index, MUSIC_TAB_OPTIONS.length);
    if (nextIndex === null) return;
    event.preventDefault();
    const next = MUSIC_TAB_OPTIONS[nextIndex].value;
    onChange(next);
    buttons.current[next]?.focus();
  }

  return (
    <div className="tabs" role="tablist" aria-label="Music view">
      {MUSIC_TAB_OPTIONS.map((option, index) => (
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
          tabIndex={option.value === value ? 0 : -1}
          className="tab"
          onClick={() => onChange(option.value)}
          onKeyDown={(event) => onKeyDown(event, index)}
        >
          {option.label}
        </button>
      ))}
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
      id={`music-panel-${tab}`}
      aria-labelledby={`music-tab-${tab}`}
      hidden={!active}
      tabIndex={0}
    >
      {children}
    </div>
  );
}

// @vitest-environment jsdom

/**
 * The split sync control's words and disabled states, rendered to static markup.
 *
 * The menu itself is a Radix dialog, whose portal does not render while closed; the list inside it
 * is exported separately so the checkboxes, descriptions and last-area guard are testable here.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { AreaId } from "../data/types";
import {
  ALL_SYNC_AREAS,
  DEFAULT_SYNC_SELECTION,
  resetSyncSelectionForTests,
} from "../lib/sync-selection";
import { SyncAreaChoices, SyncControl } from "./SyncMenu";

afterEach(() => resetSyncSelectionForTests());

function choices(areas: AreaId[]): string {
  return renderToStaticMarkup(<SyncAreaChoices areas={areas} onChange={() => {}} />);
}

function control(
  areas: AreaId[],
  options: {
    disabled?: boolean;
    disabledReason?: string | null;
    busyLabel?: string | null;
  } = {},
): string {
  return renderToStaticMarkup(
    <SyncControl
      areas={areas}
      disabled={options.disabled ?? false}
      disabledReason={options.disabledReason ?? null}
      busyLabel={options.busyLabel ?? null}
      onSync={() => {}}
      onFullResync={() => {}}
      onChange={() => {}}
    />,
  );
}

/** The checkbox that owns one area's row. */
function checkboxFor(markup: string, area: string): string {
  const index = markup.indexOf(`<span class="sync-area-label">${area}</span>`);
  expect(index).toBeGreaterThan(-1);
  const start = markup.lastIndexOf("<input", index);
  return markup.slice(start, index);
}

describe("SyncAreaChoices", () => {
  it("checks the six standard areas and leaves the Watch settings areas off", () => {
    const markup = choices(DEFAULT_SYNC_SELECTION);

    expect(markup.match(/type="checkbox"/g)).toHaveLength(9);
    expect(markup.match(/checked=""/g)).toHaveLength(6);
    expect(checkboxFor(markup, "Device")).toContain('checked=""');
    expect(checkboxFor(markup, "Files")).toContain('checked=""');
    expect(checkboxFor(markup, "Alarms")).not.toContain('checked=""');
    expect(checkboxFor(markup, "Watchfaces")).not.toContain('checked=""');
    expect(checkboxFor(markup, "Apps")).not.toContain('checked=""');
  });

  it("explains what the less obvious areas feed", () => {
    const markup = choices(DEFAULT_SYNC_SELECTION);

    expect(markup).toContain("Device also refreshes the capability list");
    expect(markup).toContain("GPS routes for workouts");
    expect(markup).toContain("TruSleep dictionary");
    expect(markup).toContain("Alarm times shown on Watch settings");
    expect(markup).toContain("Standard areas");
    expect(markup).toContain("Select all");
  });

  it("shows a narrowed selection and lets the user clear any of several areas", () => {
    const markup = choices(["sleep", "music"]);

    expect(markup.match(/checked=""/g)).toHaveLength(2);
    expect(checkboxFor(markup, "Sleep")).toContain('checked=""');
    expect(checkboxFor(markup, "Sleep")).not.toContain("disabled");
    expect(checkboxFor(markup, "Music")).not.toContain("disabled");
    expect(checkboxFor(markup, "Workouts")).not.toContain('checked=""');
  });

  it("disables the last remaining checkbox so a sync can never read nothing", () => {
    const markup = choices(["music"]);

    expect(checkboxFor(markup, "Music")).toContain('checked=""');
    expect(checkboxFor(markup, "Music")).toContain("disabled");
  });

  it("disables Select all once every area is chosen", () => {
    expect(choices(ALL_SYNC_AREAS)).toMatch(/<button[^>]*disabled[^>]*>Select all<\/button>/);
    expect(choices(DEFAULT_SYNC_SELECTION)).not.toMatch(
      /<button[^>]*disabled[^>]*>Select all<\/button>/,
    );
  });
});

describe("SyncControl", () => {
  it("keeps the plain Sync now word and no partial marker for the default", () => {
    const markup = control(DEFAULT_SYNC_SELECTION);

    expect(markup).toContain("Sync now");
    expect(markup).not.toContain("data-partial");
    expect(markup).toContain('aria-label="Choose which areas Sync now reads"');
    expect(markup).toContain('aria-haspopup="dialog"');
  });

  it("counts a narrowed selection on the button and marks the chevron", () => {
    const markup = control(["device", "activity", "sleep", "workouts"]);

    expect(markup).toContain("Sync now · 4 of 6");
    expect(markup).toContain('data-partial="true"');
    expect(markup).toContain('aria-label="Sync now · 4 of 6. Reads Device, Activity, Sleep, Workouts."');
  });

  it("disables both halves and names the running operation", () => {
    const markup = control(DEFAULT_SYNC_SELECTION, {
      disabled: true,
      disabledReason: "A music upload is running; wait for it to finish before syncing",
      busyLabel: "Uploading",
    });

    expect(markup).toContain("Uploading");
    expect(markup).toContain(
      'aria-label="A music upload is running; wait for it to finish before syncing"',
    );
    expect(markup.match(/disabled=""/g)).toHaveLength(2);
    expect(markup).toMatch(/class="btn btn-primary btn-sm sync-toggle[^"]*"[^>]*disabled=""/);
  });

  it("offers Full resync in the menu for the current selection", () => {
    const onFullResync = vi.fn();
    render(
      <SyncControl
        areas={["activity", "sleep"]}
        disabled={false}
        disabledReason={null}
        busyLabel={null}
        onSync={() => {}}
        onFullResync={onFullResync}
        onChange={() => {}}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Choose which areas Sync now reads" }));
    fireEvent.click(screen.getByRole("button", { name: "Full resync" }));

    expect(onFullResync).toHaveBeenCalledWith(["activity", "sleep"]);
    cleanup();
  });
});

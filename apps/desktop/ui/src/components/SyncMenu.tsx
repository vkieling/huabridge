/**
 * The top bar's split sync control.
 *
 * The main button runs the saved selection; the chevron opens the selection menu, a Radix dialog
 * (the project's one overlay primitive — no popover dependency). Every checkbox change is saved
 * immediately, so "Sync selected" and the main button read the same list and there is no second
 * save step to forget.
 *
 * The menu is a dialog rather than a popover so it traps focus, closes on Escape and fits the
 * narrow layout where the top bar shrinks the button to its icon.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useState } from "react";

import type { AreaId } from "../data/types";
import {
  ALL_SYNC_AREAS,
  DEFAULT_SYNC_SELECTION,
  SYNC_AREA_OPTIONS,
  isDefaultSelection,
  syncNowAriaLabel,
  syncNowLabel,
  withSyncArea,
} from "../lib/sync-selection";
import type { SyncAreaOption } from "../lib/sync-selection";
import { IconChevronRight, IconClose, IconRefresh } from "./icons";

function optionsFor(standard: boolean): SyncAreaOption[] {
  return SYNC_AREA_OPTIONS.filter((option) => option.standard === standard);
}

/** One labelled checkbox with its description; the label is the whole row so every word is clickable. */
function AreaRow({
  option,
  checked,
  disabled,
  onChange,
}: {
  option: SyncAreaOption;
  checked: boolean;
  disabled: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <label className="sync-area" data-disabled={disabled ? "true" : undefined}>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span>
        <span className="sync-area-label">{option.label}</span>
        <span className="sync-area-desc small muted">{option.description}</span>
      </span>
    </label>
  );
}

/**
 * The selection list without the dialog frame, so it can be rendered and tested on its own.
 *
 * The last selected area cannot be cleared: an empty sync has no meaning, and the store would fall
 * back to the full default anyway. The disabled checkbox says so rather than surprising the user.
 */
export function SyncAreaChoices({
  areas,
  onChange,
}: {
  areas: AreaId[];
  onChange: (next: AreaId[]) => void;
}) {
  const allSelected = ALL_SYNC_AREAS.every((area) => areas.includes(area));
  return (
    <>
      <div className="sync-menu-section">
        <div className="sync-menu-head">
          <h3 className="sync-menu-title">Standard areas</h3>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={() => onChange([...ALL_SYNC_AREAS])}
            disabled={allSelected}
          >
            Select all
          </button>
        </div>
        <div className="sync-area-list">
          {optionsFor(true).map((option) => (
            <AreaRow
              key={option.id}
              option={option}
              checked={areas.includes(option.id)}
              disabled={areas.length === 1 && areas.includes(option.id)}
              onChange={(next) => onChange(withSyncArea(areas, option.id, next))}
            />
          ))}
        </div>
      </div>

      <div className="sync-menu-section">
        <div className="sync-menu-head">
          <h3 className="sync-menu-title">Also read</h3>
          <span className="small muted">Watch settings</span>
        </div>
        <p className="small muted sync-menu-note">
          These feed Watch settings only, and each adds a short connection.
        </p>
        <div className="sync-area-list">
          {optionsFor(false).map((option) => (
            <AreaRow
              key={option.id}
              option={option}
              checked={areas.includes(option.id)}
              disabled={areas.length === 1 && areas.includes(option.id)}
              onChange={(next) => onChange(withSyncArea(areas, option.id, next))}
            />
          ))}
        </div>
      </div>
    </>
  );
}

/**
 * The split control. `busyLabel` replaces the button's word during a sync/upload/delete, and
 * `disabledReason` both disables both halves and names the reason for a screen reader.
 */
export function SyncControl({
  areas,
  disabled,
  disabledReason,
  busyLabel,
  onSync,
  onFullResync,
  onChange,
}: {
  areas: AreaId[];
  disabled: boolean;
  disabledReason: string | null;
  busyLabel: string | null;
  onSync: (areas: AreaId[]) => void;
  onFullResync: (areas: AreaId[]) => void;
  onChange: (areas: AreaId[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const label = syncNowLabel(areas);
  const partial = !isDefaultSelection(areas);
  const ariaLabel = disabled && disabledReason ? disabledReason : syncNowAriaLabel(areas);

  function sync() {
    onSync(areas);
    setOpen(false);
  }

  function fullResync() {
    onFullResync(areas);
    setOpen(false);
  }

  return (
    <div className="sync-split" data-partial={partial ? "true" : undefined}>
      <button
        type="button"
        className="btn btn-primary btn-sm sync-main"
        onClick={() => onSync(areas)}
        disabled={disabled}
        aria-label={ariaLabel}
        title={disabled && disabledReason ? disabledReason : `Reads ${areas.length} areas`}
      >
        <IconRefresh className={busyLabel ? "spin" : undefined} />
        <span className="btn-label">{busyLabel ?? label}</span>
      </button>
      <button
        type="button"
        className="btn btn-primary btn-sm sync-toggle"
        onClick={() => setOpen(true)}
        disabled={disabled}
        aria-label="Choose which areas Sync now reads"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls="sync-area-menu"
      >
        <IconChevronRight />
      </button>

      <Dialog.Root open={open} onOpenChange={setOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog sync-menu" id="sync-area-menu" aria-describedby="sync-area-menu-sub">
            <div className="dialog-head">
              <div>
                <Dialog.Title className="dialog-title">What Sync now reads</Dialog.Title>
                <Dialog.Description id="sync-area-menu-sub" className="dialog-sub">
                  Pick the watch areas each sync reads. Changes are saved as your default on this
                  computer; a screen&rsquo;s own sync button can still read one area on its own.
                </Dialog.Description>
              </div>
              <Dialog.Close asChild>
                <button type="button" className="icon-button" aria-label="Close">
                  <IconClose />
                </button>
              </Dialog.Close>
            </div>

            <div className="sync-menu-scroll">
              <SyncAreaChoices areas={areas} onChange={onChange} />
            </div>

            <div className="inline sync-menu-actions">
              <button
                type="button"
                className="btn"
                onClick={fullResync}
                disabled={disabled}
                title="Read the full window again and re-download every workout detail"
              >
                Full resync
              </button>
              <span className="topbar-spacer" />
              <button
                type="button"
                className="btn"
                onClick={() => onChange([...DEFAULT_SYNC_SELECTION])}
                disabled={isDefaultSelection(areas)}
                title="Restore the six standard areas"
              >
                Reset
              </button>
              <Dialog.Close asChild>
                <button type="button" className="btn">
                  Close
                </button>
              </Dialog.Close>
              <button type="button" className="btn btn-primary" onClick={sync}>
                Sync selected
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  );
}

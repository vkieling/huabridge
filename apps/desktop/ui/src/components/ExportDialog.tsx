/**
 * The save dialog shared by the workout and Trends exports.
 *
 * A screen names the range or workout and the formats it offers; this dialog only chooses a
 * format, calls the command and reports the command's own path. The command chooses the folder,
 * so the webview never sends a filesystem path. Cancel closes without running the command.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useState, type ReactNode } from "react";

import { errorMessage } from "../data";
import { formatBytes } from "../data/format";
import type { ExportFile } from "../data/types";
import { IconClose } from "./icons";

export interface ExportOption {
  value: string;
  label: string;
  description: string;
  disabled?: boolean;
  disabledReason?: string;
}

interface ExportDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: ReactNode;
  note?: ReactNode;
  options?: ExportOption[];
  privacy: ReactNode;
  onSave: (format: string | null) => Promise<ExportFile>;
  onReveal: () => Promise<void>;
}

export default function ExportDialog(props: ExportDialogProps) {
  // Unmounting the content is the reset: every open starts with the first enabled format and no
  // earlier result, and closing through Cancel, Escape or Done drops any pending state.
  if (!props.open) return null;
  return <ExportDialogContent {...props} />;
}

function ExportDialogContent({
  onOpenChange,
  title,
  description,
  note,
  options = [],
  privacy,
  onSave,
  onReveal,
}: ExportDialogProps) {
  const firstEnabled = options.find((option) => !option.disabled)?.value ?? options[0]?.value ?? null;
  const [format, setFormat] = useState<string | null>(firstEnabled);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState<ExportFile | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function save() {
    setSaving(true);
    setError(null);
    try {
      setSaved(await onSave(format));
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setSaving(false);
    }
  }

  async function reveal() {
    setError(null);
    try {
      await onReveal();
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  const selected = options.find((option) => option.value === format);
  const canSave = !saving && (options.length === 0 || (format !== null && !selected?.disabled));

  return (
    <Dialog.Root open onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="export-dialog-description">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">{title}</Dialog.Title>
              <Dialog.Description id="export-dialog-description" className="dialog-sub">
                {description}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label="Close">
                <IconClose />
              </button>
            </Dialog.Close>
          </div>

          <div className="stack">
            {note ? <div className="note-text">{note}</div> : null}

            {options.length > 0 ? (
              <div className="stack-sm" role="radiogroup" aria-label="File format">
                {options.map((option) => (
                  <label
                    key={option.value}
                    className="inline"
                    style={{ alignItems: "flex-start", gap: 10 }}
                  >
                    <input
                      type="radio"
                      name="export-format"
                      value={option.value}
                      checked={format === option.value}
                      disabled={saving || option.disabled}
                      onChange={() => setFormat(option.value)}
                      style={{ marginTop: 3 }}
                    />
                    <span style={{ display: "block" }}>
                      <span className="list-title" style={{ display: "block" }}>
                        {option.label}
                      </span>
                      <span className="list-sub" style={{ display: "block" }}>
                        {option.description}
                      </span>
                      {option.disabled && option.disabledReason ? (
                        <span className="list-sub" style={{ display: "block" }}>
                          {option.disabledReason}
                        </span>
                      ) : null}
                    </span>
                  </label>
                ))}
              </div>
            ) : null}

            <div className="notice notice-warning" role="note">
              <div>{privacy}</div>
            </div>
            <p className="note-text" style={{ margin: 0 }}>
              The file is written locally. This does not connect to the watch or use the network.
            </p>

            {saved ? (
              <div className="notice notice-accent" role="status">
                <div>
                  <div>
                    Saved {saved.fileName} ({formatBytes(saved.byteCount)}).
                  </div>
                  <div className="note-text mono" style={{ marginTop: 6, wordBreak: "break-all" }}>
                    {saved.path}
                  </div>
                </div>
              </div>
            ) : null}

            {error ? (
              <div className="notice notice-warning" role="alert">
                {error}
              </div>
            ) : null}

            <div className="inline">
              {saved ? (
                <>
                  <button type="button" className="btn" onClick={() => void reveal()}>
                    Reveal in Finder
                  </button>
                  <Dialog.Close asChild>
                    <button type="button" className="btn btn-primary">
                      Done
                    </button>
                  </Dialog.Close>
                </>
              ) : (
                <>
                  <Dialog.Close asChild>
                    <button type="button" className="btn" disabled={saving}>
                      Cancel
                    </button>
                  </Dialog.Close>
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => void save()}
                    disabled={!canSave}
                  >
                    {saving ? "Saving…" : error ? "Try again" : "Save"}
                  </button>
                </>
              )}
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

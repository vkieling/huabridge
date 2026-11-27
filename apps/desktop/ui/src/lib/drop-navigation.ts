/**
 * One window-level guard against a dropped URL navigating the webview.
 *
 * With the desktop shell's `dragDropEnabled: false` (needed by the platform helper), Tauri leaves
 * WKWebView's own drop handling in place, whose default is to navigate to a dropped URL or file.
 * The Music screen has its own drop zone; everywhere else a drop is quietly refused. This listener
 * cancels that default but never stops propagation, so Music's synthetic handler still sees the
 * event and provider routing stays in one place.
 *
 * Text dropped on an ordinary editable field is safe to leave alone: the browser inserts it and
 * does not navigate. Files are always blocked, including on an input, so the app has no accidental
 * audio-file import path.
 */

/** Input types that actually accept inserted text; everything else is not a safe text target. */
const TEXT_INPUT_TYPES = new Set([
  "text",
  "search",
  "url",
  "tel",
  "email",
  "password",
  "number",
]);

/**
 * The editable text control under the drop target, or null when the default must be cancelled.
 *
 * Disabled, read-only, file, checkbox and other non-text controls are not safe: a dropped file on a
 * file input would import it, and a URL on a read-only field or ordinary page has no insertion
 * target and can fall back to navigation. Contenteditable regions are safe only when they are
 * actually editable.
 */
function editableTextControl(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof Element)) return null;
  const control = target.closest("input, textarea, [contenteditable]");
  if (!(control instanceof HTMLElement)) return null;

  if (control instanceof HTMLInputElement) {
    if (control.disabled || control.readOnly) return null;
    const type = (control.getAttribute("type") ?? "text").toLowerCase();
    return TEXT_INPUT_TYPES.has(type) ? control : null;
  }

  if (control instanceof HTMLTextAreaElement) {
    return control.disabled || control.readOnly ? null : control;
  }

  const editable = control.getAttribute("contenteditable");
  return editable === null || editable.toLowerCase() === "false" ? null : control;
}

function carriesFiles(data: DataTransfer | null): boolean {
  if (data === null) return false;
  if ((data.files?.length ?? 0) > 0) return true;
  if (data.types === undefined || data.types === null) return false;
  return Array.from(data.types).some((type) => type.toLowerCase() === "files");
}

/**
 * Whether the browser's default drop action should be left alone for this event.
 *
 * Only text on an editable text control is safe; it inserts text without navigating. Everything else
 * is an external link or file drop and is cancelled by {@link installDropNavigationGuard}.
 */
export function isSafeInternalTextDrop(event: DragEvent): boolean {
  return editableTextControl(event.target) !== null && !carriesFiles(event.dataTransfer);
}

/**
 * Installs the default-preventing `dragover`/`drop` pair on a window and returns its cleanup.
 *
 * `dragover` is cancelled too: without that the browser does not deliver a `drop` event at all,
 * and Music's parser would never get the chance to refuse or accept it.
 */
export function installDropNavigationGuard(target: Window): () => void {
  const guard = (event: DragEvent) => {
    if (isSafeInternalTextDrop(event)) return;
    event.preventDefault();
  };
  target.addEventListener("dragover", guard);
  target.addEventListener("drop", guard);
  return () => {
    target.removeEventListener("dragover", guard);
    target.removeEventListener("drop", guard);
  };
}

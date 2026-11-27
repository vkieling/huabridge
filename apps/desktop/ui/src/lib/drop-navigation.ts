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

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return (
    target.closest(
      "input, textarea, [contenteditable]:not([contenteditable='false'])",
    ) !== null
  );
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
 * Only text on an editable field is safe; it inserts text without navigating. Everything else is
 * an external link or file drop and is cancelled by {@link installDropNavigationGuard}.
 */
export function isSafeInternalTextDrop(event: DragEvent): boolean {
  return isEditableTarget(event.target) && !carriesFiles(event.dataTransfer);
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

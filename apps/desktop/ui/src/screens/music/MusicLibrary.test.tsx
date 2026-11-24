import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { DeleteFailureNotice } from "./MusicLibrary";

/** Mirrors `UNREACHABLE_DELETE_NOTE` in `crates/huawei-session/src/music_manage.rs`. */
const UNREACHABLE_DELETE_NOTE =
  "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then try again. Nothing was deleted, and there is no automatic retry.";

describe("DeleteFailureNotice", () => {
  it("shows the delete guidance verbatim instead of a raw timeout", () => {
    const markup = renderToStaticMarkup(<DeleteFailureNotice message={UNREACHABLE_DELETE_NOTE} />);

    expect(markup).toContain(UNREACHABLE_DELETE_NOTE);
    expect(markup).toContain('role="alert"');
    expect(markup).not.toContain("transport timed out");
  });
});

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { MusicTabIcon } from "./MusicTabIcon";
import { MUSIC_TAB_OPTIONS } from "./tab-state";

describe("MusicTabIcon", () => {
  it("keeps every service mark in its brand colour", () => {
    const brand = {
      "pocket-casts": "var(--brand-pocketcasts)",
      youtube: "var(--brand-youtube)",
      spotify: "var(--brand-spotify)",
      "apple-music": "var(--brand-applemusic)",
    } as const;

    for (const [tab, token] of Object.entries(brand)) {
      const markup = renderToStaticMarkup(
        <MusicTabIcon tab={tab as keyof typeof brand} />,
      );
      expect(markup).toContain(`color:${token}`);
    }
  });

  it("leaves the app's own tabs to inherit the surrounding text colour", () => {
    const own = new Set(["library", "files", "transfers"]);
    const markup = MUSIC_TAB_OPTIONS.filter((option) => own.has(option.value)).map((option) =>
      renderToStaticMarkup(<MusicTabIcon tab={option.value} />),
    );

    for (const icon of markup) expect(icon).not.toContain("color:");
  });
});

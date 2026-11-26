# Watch artwork

`WatchArt.tsx` is the only watch thumbnail in the desktop UI. It draws inline SVG, so the bundle
adds no image file, no network request and no third-party asset.

- **Fit family models** (`data-illustration="watch-fit-3"`, `"watch-fit-4"`,
  `"watch-fit-4-pro"`, `"watch-fit-5"`, `"watch-fit-5-pro"`): hand-drawn illustrations of each
  model's rounded case, right-side controls, bezel and strap. The Fit 4 drawing is the verified
  watch; the other four are the experimental Fit family rows and are labelled as illustrations,
  not as verified models. They are vector silhouettes, not product photographs, and carry no
  Huawei logo or other trademark artwork. They were drawn for this repository and are covered by
  the repository licence (AGPL-3.0-or-later, `LICENSE`); no separate credit is required.
- **Fit family outline** (`data-illustration="fit-family"`): a plain Fit-shaped watch for a Fit
  model id this build has no drawing for. It is a fallback, not a model claim.
- **Every other model** (`data-illustration="generic"`): a plain round-ish watch outline.

Every drawing uses `currentColor` and translucent fills only, so it follows the light and dark
themes without a second palette. If a reusable photograph is ever added, it must come with explicit
redistribution permission, a documented licence and credit, and must be small, transparent and
bundled locally; hotlinking or searching at runtime is not acceptable.

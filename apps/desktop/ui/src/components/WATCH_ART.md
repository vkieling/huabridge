# Watch artwork

`WatchArt.tsx` is the only watch thumbnail in the desktop UI. It draws inline SVG, so the bundle
adds no image file, no network request and no third-party asset.

- **HUAWEI WATCH FIT 4** (`data-illustration="watch-fit-4"`): a hand-drawn illustration of the Fit
  4's tall rounded case, slim bezel, single right-side button and strap. It is a vector silhouette,
  not a product photograph, and carries no Huawei logo or other trademark artwork. It was drawn for
  this repository and is covered by the repository licence (AGPL-3.0-or-later, `LICENSE`);
  no separate credit is required.
- **Every other model** (`data-illustration="generic"`): a plain watch outline. The specific
  drawing is deliberately limited to the one verified model; its presence is not a statement that
  this build supports another model.

Both drawings use `currentColor` and translucent fills only, so they follow the light and dark
themes without a second palette. If a reusable photograph is ever added, it must come with explicit
redistribution permission, a documented licence and credit, and must be small, transparent and
bundled locally; hotlinking or searching at runtime is not acceptable.

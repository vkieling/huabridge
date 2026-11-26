# Desktop colour

The desktop UI is a neutral frame: warm grey ground, white sheet, ink text. Colour carries meaning
in small doses — an area's icon, a chart series, a thin marker, a soft tint behind a selectable or
status element. It is never a panel fill, a heading colour or a primary button.

The values live in `apps/desktop/ui/src/index.css` (light `:root`, dark `:root[data-theme="dark"]`).
`apps/desktop/ui/src/lib/palette.ts` is the only code interface: screens name a meaning (area,
metric, sport, stage, zone), never a hue.

## Areas

An area is a navigable part of the app. Each has a base hue (icons, marks, text) and a `-soft` tint
(badge and active-row backgrounds, checked chips).

| Area | Routes | Base | Soft | Base contrast |
| --- | --- | --- | --- | --- |
| `activity` | Today, Trends, Day details | `#17795b` | `#e3efeb` | 5.35:1 on light |
| `calories` | the calories measure and chip | `#c2410c` | `#f8e8e2` | 5.18:1 |
| `heart` | the heart-rate measure and chip | `#b02a4a` | `#f6e5e9` | 6.41:1 |
| `stress` | the stress measure and chip | `#96650a` | `#f2ede2` | 5.04:1 |
| `spo2` | the blood-oxygen measure and chip | `#1d5fa8` | `#e4ecf5` | 6.45:1 |
| `sleep` | Sleep | `#4b4ea8` | `#e9eaf5` | 7.11:1 |
| `workouts` | Workouts, one workout | `#8f3f2b` | `#f2e8e6` | 7.21:1 |
| `device` | Device | `#41546e` | `#e8eaee` | 7.73:1 |
| `watchfaces` | Watchfaces | `#6b3fa0` | `#ede8f4` | 7.38:1 |
| `music` | Music | `#a1289a` | `#f4e5f3` | 6.39:1 |
| `neutral` | Settings, App settings, Diagnostics, Connect, account help | `#5c625c` | `#ebeceb` | 6.26:1 |

Dark-theme bases are lighter so the same roles clear AA on `#161718`: activity `#4fd1a5` (9.40:1),
calories `#f59e68` (8.53:1), heart `#f08a9b` (7.53:1), stress `#e0b44e` (9.24:1), spo2 `#7fb6f0`
(8.42:1), sleep `#a5a8f0` (8.09:1), workouts `#e2937a` (7.43:1), device `#9fb4d0` (8.47:1),
watchfaces `#c0a3f5` (8.38:1), music `#e999e7` (8.70:1), neutral `#b6bab6` (9.14:1).
`lib/palette.contrast.test.ts` recomputes every row from the stylesheet.

Route mapping is one table in `components/areas.tsx` (`routeChrome`). `AppShell` wraps the screen
outlet in `RouteChromeProvider`; `PageHeader` reads it and draws the area badge. Detail routes
inherit their parent: `/today/detail` is activity, `/workouts/:id` is workouts. A screen can still
pass an explicit `area` and `icon` to `PageHeader`.

## Other colour roles

- **Sleep stages** — `--sleep-deep` indigo, `--sleep-rem` violet, `--sleep-light` sky blue,
  `--sleep-awake` amber, `--sleep-nap` / `--sleep-unknown` neutral. Marks need ≥ 3:1; they are
  fills, not text. Each has a `-soft` tint.
- **Sports** — `--sport-run`, `--sport-walk` (hiking shares walking), `--sport-cycle`,
  `--sport-strength`, `--sport-swim`, `--sport-other`. `WorkoutKind` collapses to these families in
  `sportForKind`.
- **Heart-rate zones** — `--hr-zone-1` … `--hr-zone-5`, blue → green → yellow → orange → red.
- **Music brands** — `--brand-pocketcasts`, `--brand-youtube`, `--brand-spotify`,
  `--brand-applemusic`. These are identity marks, not semantic text colours; the dark block swaps
  in lighter, dark-surface-safe variants. No `-soft` variant.
- **Legacy aliases** — `--metric-heart`/`--metric-stress` and their `-soft` names now point at the
  heart/stress areas. Old readers keep working without a change.

## Where colour may appear

- A route icon in the sidebar, and the badge beside a page title.
- Chart series, bars, points, thin reference markers, stage blocks, zone segments.
- The area dot or small icon before a stat tile's label; the value stays ink.
- A workout's sport icon, the sport dot in the workout filter, and the route's line and legend
  swatch. The route overrides `--map-route` with the sport hue in the map frame; the casing keeps
  the line legible over tiles.
- A workout's heart-rate chart draws the `--hr-zone-*` soft bands behind the heart-area line, so
  the zone cards and the plot name the same five bands.
- The inset sleep-coloured edge on the selected night row; the row keeps its neutral active tint.
- The tint behind an active nav row, a checked chip, or an area badge. Text on that tint stays ink.
- Status pills and error/positive text keep their existing semantic tokens (`--positive`,
  `--negative`, `--warning`); those are states, not areas. A stress interval is a series, not a
  state, so it takes the stress area's hue at three weights instead of green/amber/red.
- Everywhere else: neutral surface, rule, border, ink, muted, faint. Primary buttons stay
  `--primary-bg` (near-black in light, near-white in dark).

## Adding a colour

1. Add `--area-<name>` and `--area-<name>-soft` to both theme blocks in `index.css`, with a comment
   if the hue is not obvious.
2. Add the name to `AreaKey` and `AREA_KEYS` in `lib/palette.ts`; add the token pair to
   `AREA_TOKEN`. Add a `FALLBACK` entry (light value) for canvas readers.
3. Point the route at it in `components/areas.tsx` (`ROUTES`) and, if it appears in the sidebar,
   add the nav row's `area` in `AppShell.tsx`.
4. Run `npm test`: the contrast test fails if the base is under 4.5:1 on `--surface`, and the
   literal guard fails on any hex or `rgb()` you added outside the palette.

A measure that is not a new area uses `metricArea` / `metricColor`; a new sport extends the
`SPORT_BY_KIND` map rather than inventing a token in a screen.

## Checks

- `lib/palette.contrast.test.ts` — area bases ≥ 4.5:1 on `--surface`, both themes; every area has a
  soft tint.
- `lib/color-guard.test.ts` — no new hex/rgb/hsl literals in `.ts`/`.tsx`. Allowed: `palette.ts`
  fallbacks, tests, mock cover art, watch artwork.
- Screenshots from the mock (`?mock=normal&theme=light|dark`) are the visual check; see the shot
  script under `~/.cache/huawei-desktop/` for the loopback Chrome flow.

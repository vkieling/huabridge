/**
 * Inline outline icons, one set at 1.5px stroke and 16px by default. Decorative: every one that
 * labels a control sits beside the control's visible word, so no icon carries meaning alone.
 */

import type { SVGProps } from "react";

type IconProps = SVGProps<SVGSVGElement> & { size?: number };

function base({ size = 16, ...props }: IconProps) {
  return {
    width: size,
    height: size,
    viewBox: "0 0 24 24",
    fill: "none",
    strokeWidth: 1.6,
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
    "aria-hidden": true,
    focusable: false,
    ...props,
  };
}

export function IconToday(props: IconProps) {
  return (
    <svg {...base(props)}>
      <rect x="4" y="5" width="16" height="15" rx="2.5" />
      <path d="M8 3v4M16 3v4M4 10h16" />
      <path d="M8 14h3M8 17h6" />
    </svg>
  );
}

export function IconTrends(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M4 19V5M4 19h16" />
      <path d="M7 15l4-5 3 3 5-7" />
    </svg>
  );
}

export function IconSleep(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5Z" />
    </svg>
  );
}

export function IconWorkouts(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M4 9v6M7 7v10M17 7v10M20 9v6M7 12h10" />
    </svg>
  );
}

export function IconWatch(props: IconProps) {
  return (
    <svg {...base(props)}>
      <rect x="7" y="6" width="10" height="12" rx="3" />
      <path d="M9 6V3h6v3M9 18v3h6v-3" />
    </svg>
  );
}

export function IconWatchface(props: IconProps) {
  return (
    <svg {...base(props)}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 2" />
      <path d="M12 3.5v1M20.5 12h-1M12 20.5v-1M3.5 12h1" />
    </svg>
  );
}

export function IconMusic(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M9 17V6l9-2v11" />
      <circle cx="6.5" cy="17.5" r="2.5" />
      <circle cx="15.5" cy="15.5" r="2.5" />
    </svg>
  );
}

export function IconSliders(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M5 6h14M5 12h14M5 18h14" />
      <circle cx="9" cy="6" r="2" />
      <circle cx="15" cy="12" r="2" />
      <circle cx="8" cy="18" r="2" />
    </svg>
  );
}

export function IconTerminal(props: IconProps) {
  return (
    <svg {...base(props)}>
      <rect x="3" y="4" width="18" height="16" rx="2.5" />
      <path d="M7 9l3 3-3 3M13 15h4" />
    </svg>
  );
}

export function IconInfo(props: IconProps) {
  return (
    <svg {...base(props)}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5M12 8h.01" />
    </svg>
  );
}

export function IconPlug(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M9 3v5M15 3v5M7 8h10v3a5 5 0 0 1-10 0V8ZM12 16v5" />
    </svg>
  );
}

export function IconSun(props: IconProps) {
  return (
    <svg {...base(props)}>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M19.1 4.9l-1.4 1.4M6.3 17.7l-1.4 1.4" />
    </svg>
  );
}

export function IconMoon(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5Z" />
    </svg>
  );
}

export function IconMenu(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M4 7h16M4 12h16M4 17h16" />
    </svg>
  );
}

export function IconRefresh(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M20 11a8 8 0 1 0-2.3 6.3M20 5v6h-6" />
    </svg>
  );
}

export function IconClock(props: IconProps) {
  return (
    <svg {...base(props)}>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 1.8" />
    </svg>
  );
}

/**
 * A battery whose inner bar fills to `level` (0–100). An unknown level draws the outline alone and
 * a charging watch draws a bolt over the bar. Decorative: the stat's value and subline speak the
 * same fact.
 */
export function IconBattery({
  level,
  charging = false,
  ...props
}: IconProps & { level: number | null; charging?: boolean }) {
  const filled = level === null ? null : Math.max(0, Math.min(100, Math.round(level)));
  // The bar spans x 5 → 17, so 12 units is a full battery.
  const width = filled === null ? null : Math.round(filled * 0.12 * 10) / 10;
  return (
    <svg
      {...base(props)}
      data-battery-level={filled ?? "unknown"}
      data-battery-charging={charging ? "true" : "false"}
    >
      <rect x="3" y="7" width="16" height="10" rx="2.5" />
      <path d="M21 10.5v3" />
      {width !== null && width > 0 ? (
        <rect
          className="battery-fill"
          x="5"
          y="9"
          width={width}
          height="6"
          rx="1"
          fill="currentColor"
          stroke="none"
          opacity={charging ? 0.3 : 1}
        />
      ) : null}
      {charging ? (
        <path d="M13.2 8 10.4 12.2h2.1l-.4 3.2 3-4.8h-2.1l.4-2.6Z" fill="currentColor" stroke="none" />
      ) : null}
    </svg>
  );
}

export function IconClose(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M6 6l12 12M18 6 6 18" />
    </svg>
  );
}

export function IconChevronRight(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M9 5l7 7-7 7" />
    </svg>
  );
}

export function IconArrowLeft(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M19 12H5M11 6l-6 6 6 6" />
    </svg>
  );
}

export function IconAlert(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M12 4 3 20h18L12 4Z" />
      <path d="M12 10v4M12 17h.01" />
    </svg>
  );
}

export function IconMap(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M9 4 4 6v14l5-2 6 2 5-2V4l-5 2-6-2Z" />
      <path d="M9 4v14M15 6v14" />
    </svg>
  );
}

export function IconArrowRight(props: IconProps) {
  return (
    <svg {...base(props)}>
      <path d="M5 12h14M13 6l6 6-6 6" />
    </svg>
  );
}

/** The product mark: the round watch, its strap stubs and pushers, and the yellow ring and dot. */
export function BrandMark() {
  return (
    <svg width="30" height="30" viewBox="0 0 32 32" fill="none" aria-hidden focusable="false">
      <rect x="12.5" y="0.7" width="7" height="8.4" rx="2.2" fill="currentColor" />
      <rect x="12.5" y="22.9" width="7" height="8.4" rx="2.2" fill="currentColor" />
      <g transform="rotate(-30 25.1 11.2)">
        <rect x="23.9" y="8.8" width="2.1" height="4.8" rx="1" fill="currentColor" />
      </g>
      <g transform="rotate(30 25.1 20.8)">
        <rect x="23.9" y="18.4" width="2.1" height="4.8" rx="1" fill="currentColor" />
      </g>
      <circle cx="16" cy="16" r="9.5" fill="currentColor" />
      <circle cx="16" cy="16" r="7.7" fill="var(--brand-dial)" />
      <path
        d="M16 10.8A5.2 5.2 0 1 1 10.9 14.1"
        stroke="var(--brand-ring)"
        strokeWidth="2.2"
        strokeLinecap="round"
      />
      <circle cx="16" cy="16" r="1.3" fill="var(--brand-ring)" />
    </svg>
  );
}

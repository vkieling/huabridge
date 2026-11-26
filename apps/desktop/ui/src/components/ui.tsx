/**
 * Small screen furniture: page header, panel, states, pills, controls.
 *
 * These follow the app-screens chapter: labels above values, flat surfaces separated by one tone
 * step or a 1px edge, no shadows at rest, and loading/error/empty states that keep the block's
 * frame.
 */

import type { ReactNode } from "react";
import { Link } from "react-router-dom";

import type { AreaKey } from "../lib/palette";
import { AREA_ICONS, areaStyle, useRouteChrome } from "./areas";
import type { AreaIcon } from "./areas";
import { IconAlert, IconRefresh } from "./icons";
import { usePageNotice } from "./page-notice";

export function PageHeader({
  title,
  subtitle,
  actions,
  freshness,
  area,
  icon,
}: {
  title: string;
  subtitle?: ReactNode;
  actions?: ReactNode;
  freshness?: ReactNode;
  /** Override the route's area; normally the shell supplies it from the route table. */
  area?: AreaKey;
  /** Override the route's icon. */
  icon?: AreaIcon;
}) {
  const notice = usePageNotice();
  const route = useRouteChrome();
  const resolvedArea = area ?? route.area;
  const BadgeIcon = icon ?? (area ? AREA_ICONS[area] : route.Icon);
  return (
    <>
      <header className="page-header">
        <div className="page-heading" style={areaStyle(resolvedArea)}>
          <span className="area-badge" aria-hidden>
            <BadgeIcon size={18} />
          </span>
          <div className="page-heading-copy">
            <h1 className="page-title">{title}</h1>
            {subtitle ? <div className="page-sub">{subtitle}</div> : null}
          </div>
        </div>
        {actions || freshness ? (
          <div className="page-actions">
            {freshness ? <div className="freshness">{freshness}</div> : null}
            {actions}
          </div>
        ) : null}
      </header>
      {notice}
    </>
  );
}

export function Panel({
  title,
  note,
  actions,
  children,
  footer,
  className = "",
}: {
  title?: ReactNode;
  note?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
  className?: string;
}) {
  return (
    <section className={`panel ${className}`.trim()}>
      {title || note || actions ? (
        <header className="panel-head">
          <div>
            {title ? <h2 className="panel-title">{title}</h2> : null}
            {note ? <div className="panel-note">{note}</div> : null}
          </div>
          {actions}
        </header>
      ) : null}
      <div className="panel-body">{children}</div>
      {footer ? <footer className="panel-foot">{footer}</footer> : null}
    </section>
  );
}

export function Pill({
  tone = "neutral",
  children,
  title,
}: {
  tone?: "neutral" | "positive" | "negative" | "warning" | "accent" | "outline";
  children: ReactNode;
  title?: string;
}) {
  return (
    <span className={`pill pill-${tone}`} title={title}>
      {children}
    </span>
  );
}

export function LoadingBlock({ rows = 3, label = "Loading" }: { rows?: number; label?: string }) {
  return (
    <div aria-busy="true" aria-label={label}>
      <div className="skeleton skeleton-value" />
      {Array.from({ length: rows }, (_, index) => (
        <div key={index} className="skeleton skeleton-line" style={{ width: `${88 - index * 11}%` }} />
      ))}
    </div>
  );
}

export function LoadingRows({ rows = 5, label = "Loading rows" }: { rows?: number; label?: string }) {
  return (
    <div aria-busy="true" aria-label={label} className="stack-sm">
      {Array.from({ length: rows }, (_, index) => (
        <div key={index} className="skeleton" style={{ height: 18, width: `${92 - index * 7}%` }} />
      ))}
    </div>
  );
}

export function ErrorBlock({
  title = "This read failed",
  message,
  onRetry,
}: {
  title?: string;
  message: string;
  onRetry?: () => void;
}) {
  return (
    <div className="error-block" role="alert">
      <div className="inline">
        <IconAlert size={14} />
        <span className="error-title">{title}</span>
      </div>
      <p>{message}</p>
      {onRetry ? (
        <button type="button" className="btn btn-sm" onClick={onRetry}>
          <IconRefresh size={13} />
          Retry
        </button>
      ) : null}
    </div>
  );
}

export function EmptyState({
  title,
  children,
  action,
}: {
  title: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="empty">
      <div className="empty-title">{title}</div>
      {children ? <p>{children}</p> : null}
      {action}
    </div>
  );
}

export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
  disabled = false,
}: {
  label: string;
  value: T;
  /** A `mark` is an optional small cue (a sport dot) before the option's label. */
  options: { value: T; label: string; mark?: ReactNode }[];
  onChange: (value: T) => void;
  disabled?: boolean;
}) {
  return (
    <div className="segmented" role="group" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={option.value === value}
          onClick={() => onChange(option.value)}
          disabled={disabled}
        >
          {option.mark ? (
            <span className="segmented-mark" aria-hidden>
              {option.mark}
            </span>
          ) : null}
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function Switch({
  checked,
  onChange,
  label,
  disabled = false,
  describedBy,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  disabled?: boolean;
  describedBy?: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      className="switch"
      aria-checked={checked}
      aria-label={label}
      aria-describedby={describedBy}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      <span className="switch-track" aria-hidden />
    </button>
  );
}

export function Stat({
  label,
  value,
  unit,
  sub,
  area,
  icon,
}: {
  label: string;
  value: ReactNode;
  unit?: string;
  sub?: ReactNode;
  /** Optional area cue before the label; the value stays ink. */
  area?: AreaKey;
  /** A small icon instead of the default dot. */
  icon?: ReactNode;
}) {
  return (
    <div className="stat">
      <div className="stat-label" style={area ? areaStyle(area) : undefined}>
        {area ? (
          icon ? (
            <span className="stat-area-icon" aria-hidden>
              {icon}
            </span>
          ) : (
            <span className="stat-area-dot" aria-hidden />
          )
        ) : null}
        {label}
      </div>
      <div className="stat-value">
        {value}
        {unit ? <span className="unit">{unit}</span> : null}
      </div>
      {sub ? <div className="stat-sub">{sub}</div> : null}
    </div>
  );
}

export function PanelLink({ to, children }: { to: string; children: ReactNode }) {
  return (
    <Link className="panel-link" to={to}>
      {children}
    </Link>
  );
}

export function Freshness({
  label,
  onRefresh,
  refreshLabel = "Refresh this screen",
  refreshText,
  disabled = false,
}: {
  label: string;
  onRefresh?: () => void;
  refreshLabel?: string;
  /** Opt-in visible button text; when absent the control stays the icon-only button. */
  refreshText?: string;
  /** Disabled while the shell's one sync runs, so a screen cannot start a second read. */
  disabled?: boolean;
}) {
  return (
    <div className="freshness">
      <span>{label}</span>
      {onRefresh ? (
        refreshText ? (
          <button
            type="button"
            className="btn btn-sm"
            aria-label={refreshLabel}
            onClick={onRefresh}
            disabled={disabled}
          >
            {refreshText}
          </button>
        ) : (
          <button
            type="button"
            className="icon-button"
            aria-label={refreshLabel}
            onClick={onRefresh}
            disabled={disabled}
          >
            <IconRefresh />
          </button>
        )
      ) : null}
    </div>
  );
}

export function ColumnHeader({ children, className = "" }: { children: ReactNode; className?: string }) {
  return <th className={className}>{children}</th>;
}

export function EmptyTable({
  colSpan,
  children,
}: {
  colSpan: number;
  children: ReactNode;
}) {
  return (
    <tr>
      <td colSpan={colSpan} style={{ padding: "18px 12px" }}>
        <div className="empty">{children}</div>
      </td>
    </tr>
  );
}

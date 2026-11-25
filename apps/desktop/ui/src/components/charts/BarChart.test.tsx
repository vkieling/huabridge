/**
 * Bar shortcuts: the seven-day chart on Today lets each bar open its day. The chart stays a plain
 * image when no handler is supplied, so Trends and the other bar charts keep their old semantics.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { BarChart } from "./BarChart";

const DATA = [
  { key: "2026-11-16", label: "Mo", value: 6_200, detail: "Mon 16 Nov" },
  { key: "2026-11-17", label: "Tu", value: null },
  { key: "2026-11-18", label: "We", value: 0, detail: "Wed 18 Nov" },
];

function count(markup: string, token: string): number {
  return markup.split(token).length - 1;
}

describe("BarChart day shortcuts", () => {
  it("makes every bar, including a missing day, a named keyboard button when given a handler", () => {
    const markup = renderToStaticMarkup(
      <BarChart
        data={DATA}
        ariaLabel="Steps for the three days"
        unit="steps"
        formatValue={(value) => String(value)}
        onSelectKey={() => {}}
      />,
    );

    expect(count(markup, 'role="button"')).toBe(3);
    expect(markup).toContain('aria-label="Mo: 6200 steps, Mon 16 Nov. Show this day"');
    expect(markup).toContain('aria-label="Tu: No reading. Show this day"');
    expect(markup).toContain('tabindex="0"');
    expect(markup).toContain("cursor:pointer");
    // A measured zero still draws a bar; a missing day keeps only the clickable slot.
    expect(markup).toContain("Wed 18 Nov");
  });

  it("stays a plain image when no day handler is supplied", () => {
    const markup = renderToStaticMarkup(
      <BarChart data={DATA} ariaLabel="Steps for the three days" formatValue={(value) => String(value)} />,
    );

    expect(markup).not.toContain('role="button"');
    expect(markup).not.toContain("Show this day");
  });

  it("does not call the handler while rendering", () => {
    const onSelectKey = vi.fn();
    renderToStaticMarkup(
      <BarChart data={DATA} ariaLabel="Steps" onSelectKey={onSelectKey} formatValue={String} />,
    );

    expect(onSelectKey).not.toHaveBeenCalled();
  });
});

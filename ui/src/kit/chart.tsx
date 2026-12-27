/**
 * Quiet charts on plain SVG: thin marks, hairline grid, one axis, a value on hover or with the arrow
 * keys, and the same numbers as a table for anyone who cannot see them. More than five series
 * belong in a table or in small multiples.
 */
import {
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { t } from "@/i18n";
import { cx } from "./cx";
import { count } from "./format";

export type ChartKind = "bar" | "line" | "area" | "pie" | "funnel";
export type Series = { name: string; values: (number | null)[] };
export type ChartProps = {
  kind: ChartKind;
  /** What the chart shows, read aloud. Show it as a heading too. */
  label: string;
  labels: string[];
  series: Series[];
  /** How a value reads in full: money, percent. Axis ticks use `tick` or a compact count. */
  format?: (n: number) => string;
  tick?: (n: number) => string;
  height?: number;
  stacked?: boolean;
  horizontal?: boolean;
  className?: string;
};

/** One series is ink; only several need colours to tell them apart. */
const color = (i: number, of = 2) => (of === 1 ? "var(--chart-ink)" : `var(--c${(i % 5) + 1})`);

function reading(value: number | null | undefined, format: (n: number) => string) {
  return value == null ? t("No value recorded") : format(value);
}

export function Chart(p: ChartProps) {
  const format = p.format ?? ((n: number) => count(n));
  const empty = !p.labels.length || p.series.every((s) => s.values.every((v) => v === null || v === 0));
  if (empty)
    return (
      <div
        className={cx("grid place-items-center text-sm text-mute", p.className)}
        style={{ height: p.height ?? 200 }}
      >
        {t("No numbers for this period yet")}
      </div>
    );
  const whole = p.kind === "pie" || p.kind === "funnel";
  const long =
    p.kind === "bar" &&
    p.series.length === 1 &&
    p.series[0]?.values.every((v) => (v ?? 0) >= 0) &&
    (p.horizontal || p.labels.some((l) => l.length > 12));
  return (
    <figure className={cx("min-w-0", p.className)} aria-label={p.label}>
      {whole ? (
        <Parts {...p} format={format} />
      ) : long ? (
        <Bars {...p} format={format} />
      ) : (
        <Plot {...p} format={format} />
      )}
      <table className="sr-only">
        <caption>{p.label}</caption>
        <thead>
          <tr>
            <th />
            {p.series.map((s, k) => (
              <th key={k}>{s.name}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {p.labels.map((l, i) => (
            <tr key={`${l}${i}`}>
              <th>{l}</th>
              {p.series.map((s, k) => (
                <td key={k}>{reading(s.values[i], format)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}

type Inner = ChartProps & { format: (n: number) => string };

/** Round steps that cover the data: 0, 20, 40, not 0, 17, 34. */
export function ticks(min: number, max: number, want = 4): number[] {
  if (min === max) max = min + 1;
  const raw = (max - min) / want;
  const unit = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 2.5, 5, 10].find((m) => m * unit >= raw) ?? 10) * unit;
  const out: number[] = [];
  for (let v = Math.floor(min / step) * step; v < max + step * 0.999; v += step)
    out.push(Number(v.toPrecision(12)));
  return out;
}

function useWidth() {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const seen = new ResizeObserver(() => setWidth(el.clientWidth));
    seen.observe(el);
    setWidth(el.clientWidth);
    return () => seen.disconnect();
  }, []);
  return [ref, width] as const;
}

function Plot({
  kind,
  labels,
  series,
  format,
  tick = (n) => count(n, { compact: true }),
  height = 200,
  stacked,
  label,
}: Inner) {
  const [box, width] = useWidth();
  const [hover, setAt] = useState<number | null>(null);
  const n = labels.length;
  const at = hover !== null && hover < n ? hover : null;
  const sums = labels.map((_, i) => series.reduce((a, s) => a + Math.max(0, s.values[i] ?? 0), 0));
  const all = stacked ? sums : series.flatMap((s) => s.values.filter((v) => v !== null));
  const steps = ticks(Math.min(0, ...all), Math.max(0, ...all));
  const [low, high] = [steps[0] ?? 0, steps.at(-1) ?? 1];
  const left = Math.max(...steps.map((s) => tick(s).length)) * 7 + 10;
  const [top, bottom] = [8, 22];
  const w = Math.max(0, width - left - 4);
  const h = height - top - bottom;
  const y = (v: number) => top + h - ((v - low) / (high - low)) * h;
  const band = w / n;
  const x = (i: number) => left + (kind === "bar" ? band * (i + 0.5) : n === 1 ? w / 2 : (w * i) / (n - 1));
  const every = Math.max(
    1,
    Math.ceil(n / Math.max(1, Math.floor(w / (Math.max(...labels.map((l) => l.length)) * 7 + 16)))),
  );
  const pick = (e: PointerEvent) => {
    if (!w) return;
    const px = e.clientX - e.currentTarget.getBoundingClientRect().left - left;
    setAt(
      Math.min(n - 1, Math.max(0, kind === "bar" ? Math.floor(px / band) : Math.round((px / w) * (n - 1)))),
    );
  };
  const step = (e: KeyboardEvent) => {
    const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!by) return;
    e.preventDefault();
    setAt((v) => Math.min(n - 1, Math.max(0, (v ?? (by > 0 ? -1 : n)) + by)));
  };
  const thick = Math.min(24, (band * 0.72) / (stacked ? 1 : series.length));
  return (
    <>
      {series.length > 1 && <Legend names={series.map((s) => s.name)} />}
      <div
        ref={box}
        className="relative outline-offset-4"
        style={{ height }}
        role="group"
        aria-label={t("{label}. Use the arrow keys to read values.", { label })}
        tabIndex={0}
        onPointerMove={pick}
        onPointerLeave={() => setAt(null)}
        onKeyDown={step}
        onBlur={() => setAt(null)}
      >
        {width > 0 && (
          <svg width={width} height={height} className="block" aria-hidden>
            {steps.map((s) => (
              <g key={s}>
                <line
                  x1={left}
                  x2={width - 4}
                  y1={y(s)}
                  y2={y(s)}
                  stroke={s === 0 ? "var(--line-strong)" : "var(--line)"}
                />
                <text x={left - 8} y={y(s) + 4} textAnchor="end" className="nums fill-mute text-xs">
                  {tick(s)}
                </text>
              </g>
            ))}
            {labels.map(
              (l, i) =>
                i % every === 0 && (
                  <text
                    key={`${l}${i}`}
                    x={x(i)}
                    y={height - 5}
                    textAnchor={
                      kind === "bar" ? "middle" : i === 0 ? "start" : i === n - 1 ? "end" : "middle"
                    }
                    className="fill-mute text-xs"
                  >
                    {l}
                  </text>
                ),
            )}
            {kind === "bar" ? (
              <>
                {at !== null && (
                  <rect x={left + band * at} y={top} width={band} height={h} fill="var(--hover)" />
                )}
                {labels.map((_, i) => {
                  let base = 0;
                  return series.map((s, k) => {
                    const v = s.values[i] ?? 0;
                    if (!v) return null;
                    const from = stacked ? base : 0;
                    base += v;
                    const [y0, y1] = [y(from), y(from + v)];
                    const gap = stacked && from ? 2 : 0;
                    const px =
                      x(i) -
                      (stacked ? thick / 2 : (thick * series.length) / 2 - k * thick) +
                      (stacked || series.length === 1 ? 0 : 1);
                    const round = !stacked || k === series.findLastIndex((z) => (z.values[i] ?? 0) > 0);
                    return (
                      <path
                        key={`${i}-${k}`}
                        d={column(
                          px,
                          y0 - gap,
                          y1,
                          Math.max(0.5, thick - (stacked || series.length === 1 ? 0 : 2)),
                          round,
                        )}
                        fill={color(k, series.length)}
                      />
                    );
                  });
                })}
              </>
            ) : (
              <>
                {at !== null && (
                  <line x1={x(at)} x2={x(at)} y1={top} y2={top + h} stroke="var(--line-strong)" />
                )}
                {series.map((s, k) => {
                  // Keep raw values in the inspection table and tooltip. Only the plotted
                  // boundaries stack, with each lower line becoming the next area's baseline.
                  const baseline = labels.map((_, i) =>
                    stacked && kind === "area"
                      ? series.slice(0, k).reduce((v, previous) => v + (previous.values[i] ?? 0), 0)
                      : 0,
                  );
                  const plot = s.values.map((v, i) => (v === null ? null : v + baseline[i]!));
                  const runs = segments(plot);
                  // A single SVG move draws nothing. Keep isolated measurements visible
                  // without inventing a line through the gaps on either side.
                  const dots = new Set([at ?? n - 1]);
                  for (const run of runs) if (run.length === 1) dots.add(run[0]!);
                  return (
                    <g key={k}>
                      {kind === "area" &&
                        runs.map((r) => (
                          <path
                            key={r[0]}
                            d={
                              path(r, plot, x, y) +
                              path(r.toReversed(), baseline, x, y).replace(/^M/, "L") +
                              "Z"
                            }
                            fill={color(k, series.length)}
                            opacity={0.1}
                          />
                        ))}
                      {runs.map((r) => (
                        <path
                          key={r[0]}
                          d={path(r, plot, x, y)}
                          fill="none"
                          stroke={color(k, series.length)}
                          strokeWidth={2}
                          strokeLinejoin="round"
                          strokeLinecap="round"
                        />
                      ))}
                      {[...dots].map((i) => {
                        const v = plot[i];
                        return v === null || v === undefined ? null : (
                          <circle
                            key={i}
                            cx={x(i)}
                            cy={y(v)}
                            r={4}
                            fill={color(k, series.length)}
                            stroke="var(--bg)"
                            strokeWidth={2}
                          />
                        );
                      })}
                    </g>
                  );
                })}
              </>
            )}
          </svg>
        )}
        {at !== null && (
          <Bubble x={x(at)} width={width}>
            <p className="text-fg2">{labels[at]}</p>
            {series.map((s, k) => (
              <p key={k} className="flex items-center gap-2">
                {series.length > 1 && <Swatch i={k} />}
                {series.length > 1 && <span className="flex-1 text-fg2">{s.name}</span>}
                <span className="nums font-semibold">{reading(s.values[at], format)}</span>
              </p>
            ))}
          </Bubble>
        )}
        <span className="sr-only" aria-live="polite">
          {at !== null &&
            `${labels[at]}: ${series.map((s) => `${s.name} ${reading(s.values[at], format)}`).join(", ")}`}
        </span>
      </div>
    </>
  );
}

/** Runs of neighbouring points, so a missing value is a gap and not a zero. */
function segments(values: (number | null)[]): number[][] {
  const out: number[][] = [];
  values.forEach((v, i) => {
    if (v === null) return;
    const last = out.at(-1);
    if (last && last.at(-1) === i - 1) last.push(i);
    else out.push([i]);
  });
  return out;
}
const path = (run: number[], v: (number | null)[], x: (i: number) => number, y: (v: number) => number) =>
  run.map((i, k) => `${k ? "L" : "M"}${x(i)},${y(v[i] ?? 0)}`).join("");
/** A column square at the baseline with 4px corners at its data end. */
function column(x: number, y0: number, y1: number, w: number, round: boolean) {
  const r = round ? Math.min(4, w / 2, Math.abs(y0 - y1)) : 0;
  const d = y1 <= y0 ? 1 : -1;
  return `M${x},${y0}V${y1 + r * d}Q${x},${y1} ${x + r},${y1}H${x + w - r}Q${x + w},${y1} ${x + w},${y1 + r * d}V${y0}Z`;
}

const Swatch = ({ i }: { i: number }) => (
  <span aria-hidden className="size-2 shrink-0 rounded-xs" style={{ background: color(i) }} />
);
function Legend({ names }: { names: string[] }) {
  return (
    <ul className="mb-2 flex flex-wrap gap-x-4 gap-y-1 text-sm text-fg2" aria-hidden>
      {names.map((n, i) => (
        <li key={i} className="flex items-center gap-1.5">
          <Swatch i={i} />
          {n}
        </li>
      ))}
    </ul>
  );
}
function Bubble({ x, width, children }: { x: number; width: number; children: ReactNode }) {
  const flip = x > width / 2;
  return (
    <div
      aria-hidden
      className="pointer-events-none absolute top-1 z-10 min-w-28 rounded-md border border-line bg-surface px-2.5 py-1.5 text-sm shadow-lift"
      style={flip ? { right: width - x + 10 } : { left: x + 10 }}
    >
      {children}
    </div>
  );
}

/** Named things compared: one bar per row, so names read in full. */
function Bars({ labels, series, format }: Inner) {
  const values = series[0]?.values ?? [];
  const max = Math.max(...values.map((v) => v ?? 0), 1);
  return (
    <ul className="flex flex-col gap-2" aria-hidden>
      {labels.map((l, i) => (
        <li key={`${l}${i}`} className="grid grid-cols-[minmax(6rem,34%)_1fr] items-center gap-3">
          <span className="truncate text-sm text-fg2" title={l}>
            {l}
          </span>
          <span className="flex items-center gap-2">
            <span
              className="h-3.5 rounded-r-sm"
              style={{ width: `${((values[i] ?? 0) / max) * 78}%`, background: "var(--chart-ink)" }}
            />
            <span className="nums whitespace-nowrap text-sm">{reading(values[i], format)}</span>
          </span>
        </li>
      ))}
    </ul>
  );
}

/** Shares of one whole as a split bar, or stages of a funnel. Clearer than angles, and it fits a phone. */
function Parts({ kind, labels, series, format }: Inner) {
  const values = (series[0]?.values ?? []).map((v) => Math.max(0, v ?? 0));
  const total = values.reduce((a, b) => a + b, 0);
  const first = values[0] || 1;
  const order =
    kind === "funnel"
      ? values.map((_, i) => i)
      : values.map((_, i) => i).toSorted((a, b) => (values[b] ?? 0) - (values[a] ?? 0));
  // Beyond five, the small ones share one colour and one name.
  const shown = kind === "pie" && order.length > 5 ? order.slice(0, 4) : order;
  const rest = order.slice(shown.length).reduce((a, i) => a + (values[i] ?? 0), 0);
  const rows = [
    ...shown.map((i) => ({ name: labels[i] ?? "", v: values[i] ?? 0 })),
    ...(rest ? [{ name: t("Everything else"), v: rest }] : []),
  ];
  const share = (v: number) => `${Math.round((v / (kind === "funnel" ? first : total || 1)) * 100)}%`;
  if (kind === "funnel")
    return (
      <ul className="flex flex-col gap-2.5" aria-hidden>
        {rows.map((r) => (
          <li key={r.name}>
            <span className="flex justify-between gap-3 text-sm">
              <span className="truncate text-fg2">{r.name}</span>
              <span className="nums">
                {format(r.v)} <span className="inline-block w-10 text-right text-mute">{share(r.v)}</span>
              </span>
            </span>
            <span className="mt-1 block h-2 rounded-sm bg-hover">
              <span
                className="block h-full rounded-sm"
                style={{ width: `${(r.v / first) * 100}%`, background: "var(--chart-ink)" }}
              />
            </span>
          </li>
        ))}
      </ul>
    );
  return (
    <div aria-hidden>
      <div className="flex h-2.5 gap-0.5 overflow-hidden rounded-sm">
        {rows.map((r, i) => (
          <span
            key={r.name}
            style={{
              width: `${(r.v / total) * 100}%`,
              background: i < 4 || !rest ? color(i) : "var(--chart-rest)",
            }}
          />
        ))}
      </div>
      <ul className="mt-3 flex flex-col gap-1.5 text-sm">
        {rows.map((r, i) => (
          <li key={r.name} className="flex items-center gap-2">
            <span
              className="size-2 rounded-xs"
              style={{ background: i < 4 || !rest ? color(i) : "var(--chart-rest)" }}
            />
            <span className="min-w-0 flex-1 truncate text-fg2">{r.name}</span>
            <span className="nums">{format(r.v)}</span>
            <span className="nums w-10 text-right text-mute">{share(r.v)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The shape of a trend beside a number. Not for reading values. */
export function Spark({
  values,
  width = 72,
  height = 20,
  className,
}: {
  values: number[];
  width?: number;
  height?: number;
  className?: string;
}) {
  if (values.length < 2) return null;
  const [min, max] = [Math.min(...values), Math.max(...values)];
  const x = (i: number) => 2 + (i * (width - 4)) / (values.length - 1);
  const y = (v: number) => height - 3 - ((v - min) / (max - min || 1)) * (height - 6);
  const last = values.length - 1;
  return (
    <svg width={width} height={height} aria-hidden className={cx("shrink-0", className)}>
      <path
        d={values.map((v, i) => `${i ? "L" : "M"}${x(i)},${y(v)}`).join("")}
        fill="none"
        stroke="var(--chart-rest)"
        strokeWidth={1.5}
        strokeLinejoin="round"
      />
      <circle cx={x(last)} cy={y(values[last] ?? 0)} r={2.5} fill="var(--chart-ink)" />
    </svg>
  );
}

/** How much of a limit is used. Turns amber near the end and red past it. */
export function Meter({ value, label, className }: { value: number; label: string; className?: string }) {
  const part = Math.min(1, Math.max(0, value));
  return (
    <span
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(part * 100)}
      className={cx("block h-1.5 overflow-hidden rounded-sm bg-press", className)}
    >
      <span
        className={cx(
          "block h-full rounded-sm",
          value >= 1 ? "bg-fail-ring" : value >= 0.8 ? "bg-wait-ring" : "bg-accent",
        )}
        style={{ width: `${part * 100}%` }}
      />
    </span>
  );
}

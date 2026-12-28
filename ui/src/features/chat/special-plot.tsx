import { use, useState } from "react";
import { t } from "@/i18n";
import { Chart } from "@/kit/chart";
import { View } from "@/kit/view";
import { AddQuote } from "./quote-context";
import type { ChartData } from "./chart-data";
import { SeriesPlot } from "./series-plot";

const color = (i: number) => "var(--c" + (1 + (i % 5)) + ")";
const short = (s: string) => (s.length > 18 ? s.slice(0, 17) + "…" : s);

/** The same underlying data remains available, even if a plot can't be drawn. */
export function SpecialPlot({
  chart,
  presenting = false,
  exact = false,
}: {
  chart: ChartData;
  presenting?: boolean;
  exact?: boolean;
}) {
  const { kind, rows, header, title } = chart;
  const quote = use(AddQuote);
  const [show, set] = useState(false);
  if (presenting) return <Plot chart={chart} />;
  const numeric = (i: number) => {
    if (kind === "scatter") return i < 2;
    if (kind === "gauge") return true;
    if (kind === "sankey") return i === 2;
    return kind !== "gantt" && i > 0;
  };
  const table = {
    type: "table",
    columns: header.map((label, i) => ({ label, key: "c" + i, numeric: numeric(i) })),
    rows: rows.map((row) =>
      Object.fromEntries(row.map((v, i) => ["c" + i, !exact && numeric(i) ? Number(v) : v])),
    ),
  };
  return (
    <>
      <div hidden={show}>
        <Plot chart={chart} />
      </div>
      <button
        className="my-2 text-sm font-medium text-accent-text hover:underline"
        type="button"
        aria-expanded={show}
        onClick={() => set(!show)}
      >
        {show ? t("Back to chart") : t("View data")}
      </button>
      {show && (
        <View
          spec={table}
          explore={{ title, unit: chart.unit, expanded: false, quote: quote ?? undefined }}
        />
      )}
    </>
  );
}

function Plot({ chart }: { chart: ChartData }) {
  const { kind, header, rows, title } = chart;
  if (kind === "sankey" || kind === "gantt" || kind === "candlestick")
    return <SeriesPlot kind={kind} header={header} rows={rows} />;
  if (kind === "gauge") {
    const [a, b] = rows[0]!;
    const ratio = Number(a) / Number(b);
    return (
      <div className="mx-auto max-w-72 text-center">
        <svg viewBox="0 0 240 140" className="w-full" aria-hidden>
          <path
            d="M20 119 A100 100 0 0 1 220 119"
            stroke="var(--line)"
            strokeWidth="18"
            fill="none"
            strokeLinecap="round"
          />
          <path
            d="M20 119 A100 100 0 0 1 220 119"
            stroke={ratio > 1 ? "var(--wait)" : "var(--accent-text)"}
            pathLength="100"
            strokeWidth="18"
            strokeDasharray={Math.min(100, ratio * 100) + " 100"}
            fill="none"
            strokeLinecap="round"
          />
          <text x="120" y="106" textAnchor="middle" fill="currentColor" fontSize="30" fontWeight="600">
            {(ratio * 100).toFixed(1)}%
          </text>
        </svg>
        <p className="nums text-sm text-fg2">
          {header[0]} {a} · {header[1]} {b}
        </p>
      </div>
    );
  }
  if (kind === "scatter") return <Scatter chart={chart} />;
  const labels = rows.map((r) => r[0]!);
  const series = header.slice(1).map((name, i) => ({ name, values: rows.map((r) => Number(r[i + 1])) }));
  if (kind === "radar") {
    const max = Math.max(0, ...series.flatMap((s) => s.values)) || 1;
    const point = (i: number, r: number) => {
      const angle = (i * Math.PI * 2) / rows.length;
      return [270 + Math.sin(angle) * r, 145 - Math.cos(angle) * r];
    };
    const shape = (radius: (i: number) => number) =>
      labels.map((_, i) => point(i, radius(i)).join(",")).join(" ");
    return (
      <div>
        <svg
          viewBox="0 0 540 290"
          className="max-h-80 w-full"
          aria-label={title || t("Radar chart")}
          role="img"
        >
          {[25, 50, 75, 100].map((r) => (
            <polygon key={r} fill="none" stroke="var(--line-strong)" points={shape(() => r)} />
          ))}
          {labels.map((label, i) => {
            const [x, y] = point(i, 122);
            return (
              <text key={i} x={x} y={y} textAnchor="middle" fontSize="13" fill="var(--fg2)" dy=".3em">
                <title>{label}</title>
                {short(label)}
              </text>
            );
          })}
          {series.map((s, i) => (
            <polygon
              key={i}
              stroke={color(i)}
              strokeWidth="2.5"
              fill={color(i)}
              fillOpacity=".11"
              points={shape((n) => (100 * s.values[n]!) / max)}
            >
              <title>{s.name + " · " + s.values.join(", ")}</title>
            </polygon>
          ))}
        </svg>
        <div className="flex flex-wrap justify-center gap-3 text-sm">
          {series.map((s, i) => (
            <span key={i} className="flex items-center gap-1.5">
              <span className="size-2 rounded-full" style={{ background: color(i) }} />
              {s.name}
            </span>
          ))}
          <span className="text-mute">0 – {max}</span>
        </div>
      </div>
    );
  }
  if (kind === "heatmap") {
    const values = series[0]!.values;
    const min = Math.min(...values),
      max = Math.max(...values);
    return (
      <div>
        <div className="mb-2 flex justify-between text-sm text-fg2">
          <span>{header[1]}</span>
          <span className="nums">
            {min} – {max}
          </span>
        </div>
        <div className="grid grid-cols-[repeat(auto-fit,minmax(5.5rem,1fr))] gap-1">
          {labels.map((day, i) => {
            const weight = max === min ? 0.5 : (values[i]! - min) / (max - min);
            return (
              <div
                key={i}
                className="relative overflow-hidden rounded-lg border border-line px-2 py-1.5 text-sm"
              >
                <div className="absolute inset-0 bg-accent" style={{ opacity: 0.04 + weight * 0.36 }} />
                <p className="relative truncate" title={day}>
                  {day}
                </p>
                <p className="nums relative text-base font-semibold">{values[i]}</p>
              </div>
            );
          })}
        </div>
      </div>
    );
  }
  return (
    <Chart
      kind={kind}
      label={title || header.slice(1).join(", ")}
      labels={labels}
      series={series}
      stacked={chart.stacked}
      horizontal={chart.horizontal}
    />
  );
}

function Scatter({ chart }: { chart: ChartData }) {
  const { rows, header } = chart;
  const [selected, select] = useState(0);
  const active = rows[selected] ?? rows[0]!;
  const points = rows.map((r) => ({ x: Number(r[0]), y: Number(r[1]), name: r[2] }));
  const axis = (vals: number[]) => {
    const min = Math.min(...vals),
      max = Math.max(...vals);
    return { min, max, position: (v: number) => (max === min ? 0.5 : (v - min) / (max - min)) };
  };
  const x = axis(points.map((p) => p.x)),
    y = axis(points.map((p) => p.y));
  const groups = [...new Set(points.map((p) => p.name))];
  return (
    <div>
      <svg
        tabIndex={0}
        className="w-full"
        viewBox="0 0 520 255"
        role="img"
        aria-label={t("Scatter plot. Use the arrow keys to inspect points.")}
        onKeyDown={(e) => {
          if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
            e.preventDefault();
            select((selected + (e.key === "ArrowRight" ? 1 : -1) + rows.length) % rows.length);
          }
        }}
      >
        <path stroke="var(--line-strong)" fill="none" d="M70 20 V212 H495" />
        <g fontSize="12" fill="var(--fg2)" textAnchor="end">
          <text x="62" y="25">
            {y.max}
          </text>
          <text x="62" y="212">
            {y.min}
          </text>
          <text x="70" y="236" textAnchor="start">
            {x.min}
          </text>
          <text x="495" y="236">
            {x.max}
          </text>
        </g>
        {points.map((p, i) => (
          <circle
            key={i}
            cx={70 + x.position(p.x) * 425}
            cy={212 - y.position(p.y) * 192}
            r={i === selected ? 7 : 5}
            fill={color(groups.indexOf(p.name))}
            stroke={i === selected ? "var(--fg)" : "var(--surface)"}
            strokeWidth={1.5}
            onPointerEnter={() => select(i)}
            onPointerDown={() => select(i)}
          >
            <title>{rows[i]!.join(" · ")}</title>
          </circle>
        ))}
      </svg>
      <p aria-live="polite" className="nums text-center text-sm text-fg2">
        {active.map((v, i) => header[i] + " " + v).join(" · ")}
      </p>
    </div>
  );
}

import { type ReactNode, useId, useLayoutEffect, useRef, useState } from "react";
import { ArrowRight } from "lucide-react";
import { locale, t } from "@/i18n";
import { numberCell } from "./chart-data";

type Series = { kind: "gantt" | "sankey" | "candlestick"; header: string[]; rows: string[][] };
type Data = Omit<Series, "kind">;
const color = (i: number) => `var(--c${(i % 5) + 1})`;
const shorten = (label: string, n: number) => {
  const letters = Array.from(label);
  return letters.length <= n ? label : letters.slice(0, n - 1).join("") + "…";
};

function Frame({
  width,
  height,
  label,
  children,
}: {
  width: number;
  height: number;
  label: string;
  children: ReactNode;
}) {
  const frame = useRef<HTMLDivElement>(null);
  const hint = useId();
  const [position, setPosition] = useState<"fits" | "more" | "end">("fits");
  useLayoutEffect(() => {
    const el = frame.current!;
    const measure = () => {
      const max = el.scrollWidth - el.clientWidth;
      setPosition(max <= 1 ? "fits" : el.scrollLeft >= max - 1 ? "end" : "more");
    };
    const resize = new ResizeObserver(measure);
    resize.observe(el);
    el.addEventListener("scroll", measure, { passive: true });
    measure();
    return () => {
      resize.disconnect();
      el.removeEventListener("scroll", measure);
    };
  }, [width]);

  return (
    <>
      <div
        ref={frame}
        aria-describedby={position === "more" ? hint : undefined}
        className="max-h-96 max-w-full overflow-auto rounded-sm"
        tabIndex={0}
        role="region"
        aria-label={label}
      >
        <svg
          role="img"
          aria-label={label}
          width={width}
          height={height}
          fill="var(--chart-ink)"
          fontSize={12}
          className="mx-auto block shrink-0 tabular-nums"
          style={{ minWidth: width }}
        >
          {children}
        </svg>
      </div>
      {/* Keep the row in place at the end so panning never moves the controls below. */}
      {position !== "fits" && (
        <div
          id={hint}
          className="flex items-center justify-end gap-1 text-xs text-mute print:hidden"
          style={{ visibility: position === "end" ? "hidden" : undefined }}
        >
          {t("Scroll right to see more")}
          <ArrowRight size={14} aria-hidden />
        </div>
      )}
    </>
  );
}

const note = (text: string) => <p className="text-sm text-mute">{text}</p>;
const ms = 86_400_000;
function day(text: string) {
  if (!/^\d{4}-\d\d-\d\d$/.test(text)) return null;
  const stamp = Date.parse(text + "T00:00:00Z");
  return Number.isFinite(stamp) && new Date(stamp).toISOString().slice(0, 10) === text ? stamp / ms : null;
}

// Always include both ends, even for a single observation.
function ticks(count: number, max: number, width: number) {
  // Rounded indices can crowd two dates even when the average gap looks fine.
  const gap = Math.ceil((84 * count) / width);
  const n = Math.min(max, 1 + Math.floor((count - 1) / gap));
  return Array.from({ length: n }, (_, i) => Math.round((i * (count - 1)) / Math.max(1, n - 1)));
}

function timeline({ header, rows }: Data) {
  const invalid = () =>
    note(t("Use a task and two dates in YYYY-MM-DD order. The end cannot come before the start."));
  if (header.length !== 3 && header.length !== 4) return invalid();
  const tasks = [];
  const groups = new Map<string, number>();
  for (const row of rows) {
    const [name = "", start = "", end = "", group = ""] = row;
    const first = day(start),
      last = day(end);
    if (!name.trim() || first === null || last === null || first > last) return invalid();
    if (!groups.has(group)) groups.set(group, groups.size);
    tasks.push({ name, first, last, group, description: row.filter(Boolean).join(" · ") });
  }
  const from = Math.min(...tasks.map((r) => r.first));
  const days = Math.max(...tasks.map((r) => r.last)) - from + 1;
  const grouped = tasks.some((r) => r.group);
  const left = 150,
    span = 350,
    step = grouped ? 40 : 30;
  const height = tasks.length * step + 32;
  // Inclusive dates keep one-day tasks visible. Ticks sit at each day's midpoint.
  const x = (i: number) => left + (i * span) / days;
  return (
    <Frame label={t("Task timeline")} width={540} height={height}>
      {ticks(days, 4, span).map((i) => {
        const pos = x(i + 0.5);
        return (
          <g key={i}>
            <line x1={pos} x2={pos} y1={22} y2={height} stroke="var(--line)" />
            <text x={pos} y={14} textAnchor="middle">
              {new Date((i + from) * ms).toISOString().slice(0, 10)}
            </text>
          </g>
        );
      })}
      {tasks.map(({ name, first, last, group, description }, i) => {
        const width = ((last - first + 1) * span) / days;
        const y = 30 + step * (i + 0.5);
        return (
          <g key={i}>
            <title>{description}</title>
            <text x={4} y={y + (group ? -3 : 4)}>
              {shorten(name, 17)}
            </text>
            {group && (
              <text x={4} y={y + 12} fill="var(--mute)" fontSize={11}>
                {shorten(group, 17)}
              </text>
            )}
            <rect
              x={Math.min(x(first - from), left + span - 1)}
              y={y - 7}
              width={Math.max(1, width)}
              height={14}
              rx={3}
              fill={color(groups.get(group)!)}
            />
          </g>
        );
      })}
    </Frame>
  );
}

function candles({ header, rows }: Data) {
  const invalid = () =>
    note(
      t(
        "Use one row per day in YYYY-MM-DD format. Opening and closing values must be between the low and the high.",
      ),
    );
  if (header.length !== 5) return invalid();
  const days = new Set<string>();
  const prices: {
    date: string;
    open: number;
    high: number;
    low: number;
    close: number;
    description: string;
  }[] = [];
  for (const row of rows) {
    const date = row[0]!;
    const [open, high, low, close] = row.slice(1).map(numberCell);
    if (
      day(date) === null ||
      days.has(date) ||
      open == null ||
      close == null ||
      high == null ||
      low == null ||
      high < Math.max(open, close) ||
      low > Math.min(open, close)
    )
      return invalid();
    days.add(date);
    prices.push({
      date,
      open,
      high,
      low,
      close,
      description: row.map((value, i) => header[i] + " " + value).join(" · "),
    });
  }
  prices.sort((a, b) => a.date.localeCompare(b.date));
  const low = Math.min(...prices.map((r) => r.low)),
    high = Math.max(...prices.map((r) => r.high));
  const span = high - low;
  const y = (value: number) => (span === 0 ? 112 : 208 - (192 * (value - low)) / span);
  const marks = span === 0 ? [low] : Array.from({ length: 5 }, (_, i) => low + (i * span) / 4);
  let labels: string[] = [];
  for (const precision of [5, 8, 12, 16]) {
    const fmt = new Intl.NumberFormat(locale(), { maximumSignificantDigits: precision, useGrouping: false });
    labels = marks.map((n) => fmt.format(n));
    if (new Set(labels).size === marks.length) break;
  }
  if (new Set(labels).size !== marks.length) {
    marks.splice(0, marks.length, low, high);
    labels = marks.map(String);
  }
  const left = Math.max(3, ...labels.map((l) => l.length)) * 8 + 20;
  const plot = Math.max(400, prices.length * 14);
  const x = (i: number) => left + ((i + 0.5) * plot) / prices.length;
  const body = Math.min(22, (plot / prices.length) * 0.6);
  return (
    <>
      <Frame label={t("Daily prices")} width={left + plot + 42} height={244}>
        {marks.map((mark, i) => (
          <g key={i}>
            <text x={left - 10} y={y(mark) + 4} textAnchor="end">
              {labels[i]}
            </text>
            <line x1={left} x2={left + plot} y1={y(mark)} y2={y(mark)} stroke="var(--line)" />
          </g>
        ))}
        {ticks(prices.length, Math.floor(plot / 108), plot).map((i) => (
          <text key={i} x={x(i)} y={234} textAnchor="middle">
            {prices[i]!.date}
          </text>
        ))}
        {prices.map(({ date, open, high, low, close, description }, i) => {
          const stroke = close === open ? "var(--chart-ink)" : color(close > open ? 0 : 1);
          return (
            <g key={date}>
              <title>{description}</title>
              <line x1={x(i)} x2={x(i)} y1={y(high)} y2={y(low)} stroke={stroke} strokeWidth={1.5} />
              {open === close ? (
                <line
                  x1={x(i) - body / 2}
                  x2={x(i) + body / 2}
                  y1={y(open)}
                  y2={y(open)}
                  stroke={stroke}
                  strokeWidth={2}
                />
              ) : (
                <rect
                  x={x(i) - body / 2}
                  y={y(Math.max(open, close))}
                  width={body}
                  height={Math.abs(y(close) - y(open))}
                  fill={close > open ? "var(--surface)" : stroke}
                  stroke={stroke}
                  strokeWidth={1.5}
                />
              )}
            </g>
          );
        })}
      </Frame>
      <p className="text-xs text-mute">
        {t("Hollow bars show a rise, solid bars a fall and a line no change.")}
      </p>
    </>
  );
}

type Station = {
  name: string;
  index: number;
  column: number;
  incoming: number;
  outgoing: number;
  before: Map<Station, number>;
  after: Map<Station, number>;
  x: number;
  y: number;
};
const station = (name: string, index: number): Station => ({
  name,
  index,
  column: 0,
  incoming: 0,
  outgoing: 0,
  before: new Map(),
  after: new Map(),
  x: 0,
  y: 0,
});
const total = (s: Station) => Math.max(s.incoming, s.outgoing);
const dense = () => note(t("This diagram is too dense to read. Try fewer steps or use the table."));

function sankey({ header, rows }: Data) {
  const invalid = () => note(t("Use positive amounts between named steps. A flow cannot loop back."));
  if (header.length !== 3) return invalid();
  const nodes = new Map<string, Station>();
  function get(name: string) {
    if (!nodes.has(name)) nodes.set(name, station(name, nodes.size));
    return nodes.get(name)!;
  }
  for (const row of rows) {
    const amount = numberCell(row[2]!);
    if (!row[0]!.trim() || !row[1]!.trim() || amount === null || amount <= 0) return invalid();
    const from = get(row[0]!),
      to = get(row[1]!);
    const value = (from.after.get(to) ?? 0) + amount;
    from.after.set(to, value);
    to.before.set(from, value);
    from.outgoing += amount;
    to.incoming += amount;
    if (nodes.size > 40 || from.outgoing > Number.MAX_SAFE_INTEGER || to.incoming > Number.MAX_SAFE_INTEGER)
      return dense();
  }

  // A node can only be placed when all of its inputs have been placed.
  const pending = new Set(nodes.values());
  while (pending.size) {
    const count = pending.size;
    for (const node of pending) {
      if ([...node.before.keys()].some((n) => pending.has(n))) continue;
      node.column = Math.max(0, ...[...node.before.keys()].map((n) => n.column + 1));
      pending.delete(node);
    }
    if (pending.size === count) return invalid();
  }
  const last = Math.max(...Array.from(nodes.values(), (n) => n.column));
  if (last > 7) return dense();
  const columns = Array.from({ length: last + 1 }, () => [] as Station[]);
  for (const node of nodes.values()) {
    if (!node.after.size) node.column = last;
    columns[node.column]!.push(node);
  }

  // Reserve space for a ribbon crossing a column so it never passes through a node.
  const links = [];
  for (const from of nodes.values()) {
    for (const [to, value] of from.after) {
      const waypoints = [];
      for (let i = from.column + 1; i < to.column; i++) {
        const via = station("", from.index);
        via.incoming = via.outgoing = value;
        columns[i]!.push(via);
        waypoints.push(via);
      }
      links.push({ from, to, value, waypoints });
    }
  }
  const count = Math.max(...columns.map((c) => c.length));
  if (count > 16) return dense();
  const gap = 30;
  const height = Math.max(205, count * 56);
  const width = Math.max(460, last * 185 + 226);
  const sizes = columns.map((c) => c.reduce((sum, n) => sum + total(n), 0));
  const scale = Math.min(...columns.map((c, i) => (height - c.length * gap) / sizes[i]!));
  if (links.some((l) => l.value * scale < 0.65)) return dense();
  columns.forEach((column, i) => {
    const spacing = (height - sizes[i]! * scale) / column.length;
    let y = spacing / 2;
    for (const node of column) {
      node.x = 110 + ((width - 230) * i) / last;
      node.y = y;
      y += total(node) * scale + spacing;
    }
  });
  const format = new Intl.NumberFormat(locale(), { maximumSignificantDigits: 15 });
  // Both edges share one thickness scale. A difference between input and output
  // leaves a visible gap instead of scaling away the change.
  const sent = new Map<Station, number>(),
    received = new Map<Station, number>();
  function offset(node: Station, used: Map<Station, number>, amount: number) {
    const usedHere = used.get(node) ?? 0;
    used.set(node, usedHere + amount);
    return node.y + usedHere;
  }
  links.sort((a, b) => a.from.y - b.from.y || a.to.y - b.to.y);
  return (
    <Frame label={t("Flow amounts")} width={width} height={height}>
      {links.map(({ from, to, value, waypoints }, i) => {
        const h = value * scale;
        const path = [
          { x: from.x + 10, y: offset(from, sent, h) },
          ...waypoints,
          { x: to.x, y: offset(to, received, h) },
        ];
        const edge = (points: { x: number; y: number }[], dy: number) =>
          points
            .map(({ x, y }, j) => {
              if (!j) return x + " " + (y + dy);
              const prev = points[j - 1]!,
                mid = (prev.x + x) / 2;
              return "C" + mid + " " + (prev.y + dy) + " " + mid + " " + (y + dy) + " " + x + " " + (y + dy);
            })
            .join(" ");
        return (
          <path
            key={i}
            d={"M" + edge(path, 0) + " L" + edge(path.toReversed(), h) + " Z"}
            fill={color(from.index)}
            fillOpacity={0.38}
          >
            <title>{from.name + " → " + to.name + " · " + format.format(value)}</title>
          </path>
        );
      })}
      {[...nodes.values()].map((n) => {
        const h = total(n) * scale;
        const first = n.column === 0;
        const x = n.x + (first ? -7 : 17);
        const amount =
          n.incoming && n.outgoing && n.incoming !== n.outgoing
            ? format.format(n.incoming) + " → " + format.format(n.outgoing)
            : format.format(total(n));
        const visible = amount.length <= 13;
        const label = t("{name} received {incoming} and sent {outgoing}", {
          name: n.name,
          incoming: format.format(n.incoming),
          outgoing: format.format(n.outgoing),
        });
        return (
          <g key={n.index}>
            <title>{label}</title>
            <rect x={n.x} width={10} y={n.y} height={h} fill={color(n.index)} rx={Math.min(2, h / 4)} />
            <text
              x={x}
              y={n.y + h / 2 + (visible ? -2 : 4)}
              textAnchor={first ? "end" : "start"}
              stroke="var(--surface)"
              strokeWidth={3}
              paintOrder="stroke"
            >
              {shorten(n.name, 12)}
              {visible && (
                <tspan x={x} dy={14} fontSize={11}>
                  {amount}
                </tspan>
              )}
            </text>
          </g>
        );
      })}
    </Frame>
  );
}

export function SeriesPlot({ kind, header, rows }: Series) {
  const maxRows = { gantt: 60, sankey: 100, candlestick: 120 }[kind];
  if (
    !rows.length ||
    rows.length > maxRows ||
    header.length > 5 ||
    rows.some((row) => row.length !== header.length || row.some((cell) => cell.length > 160))
  )
    return dense();
  switch (kind) {
    case "gantt":
      return timeline({ header, rows });
    case "candlestick":
      return candles({ header, rows });
    case "sankey":
      return sankey({ header, rows });
  }
}

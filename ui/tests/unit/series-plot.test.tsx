import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { SeriesPlot } from "@/features/chat/series-plot";

const headers = {
  gantt: ["task", "start", "end"],
  candlestick: ["day", "open", "high", "low", "close"],
  sankey: ["from", "to", "amount"],
};
function draw(kind: keyof typeof headers, rows: string[][], header = headers[kind]) {
  return renderToStaticMarkup(<SeriesPlot kind={kind} header={header} rows={rows} />);
}

describe("chat timelines", () => {
  it("draws inclusive day widths across leap day and preserves team labels", () => {
    const svg = draw(
      "gantt",
      [
        ["Brief", "2024-02-28", "2024-02-28", "Sales"],
        ["Review", "2024-02-29", "2024-03-01", "Delivery"],
        ["Launch", "2024-03-02", "2024-03-02", "Delivery"],
      ],
      [...headers.gantt, "team"],
    );
    expect(svg).toContain('aria-label="Task timeline"');
    expect(svg).toContain("Review · 2024-02-29 · 2024-03-01 · Delivery");
    const bars = Array.from(svg.matchAll(/<rect [^>]*width="([\d.]+)"/g), (m) => Number(m[1]));
    expect(bars).toHaveLength(3);
    expect(bars[0]).toBeGreaterThan(0);
    expect(bars[1]).toBe(bars[0]! * 2);
    expect(bars[0]).toBe(bars[2]);
  });
  it("keeps both endpoints visible without overlapping date labels", () => {
    const svg = draw("gantt", [["Steps", "2026-06-01", "2026-06-06"]]);
    const labels = Array.from(svg.matchAll(/<text x="([\d.]+)"[^>]*>(2026-06-\d+)<\/text>/g));
    expect(labels.at(0)?.[2]).toBe("2026-06-01");
    expect(labels.at(-1)?.[2]).toBe("2026-06-06");
    for (let i = 1; i < labels.length; i++)
      expect(Number(labels[i]![1]) - Number(labels[i - 1]![1])).toBeGreaterThan(80);
  });
  it.each([
    ["2023-02-29", "2023-03-01"],
    ["2024-02-29", "2024-02-28"],
    ["2024-02-29T00:00:00Z", "2024-03-01"],
    ["2024-2-29", "2024-03-01"],
  ])("leaves ambiguous or reversed dates in the table (%s, %s)", (start, end) => {
    const result = draw("gantt", [["Review", start, end]]);
    expect(result).not.toContain("<svg");
    expect(result).toContain("YYYY-MM-DD");
  });
});

describe("daily prices", () => {
  it("sorts trading days and separates rises and falls without relying on colour", () => {
    const svg = draw("candlestick", [
      ["2026-01-03", "20", "20", "8", "15"],
      ["2026-01-01", "10", "12", "9", "11"],
    ]);
    expect(svg.indexOf("day 2026-01-01")).toBeLessThan(svg.indexOf("day 2026-01-03"));
    expect(svg).toMatch(/<rect [^>]*fill="var\(--surface\)"/);
    expect(svg).toMatch(/<rect [^>]*fill="var\(--c2\)"/);
    expect(svg).toContain("open 10 · high 12 · low 9 · close 11");
  });
  it("draws a horizontal line for a flat day without dividing by zero", () => {
    const svg = draw("candlestick", [["2026-01-03", "12", "12", "12", "12"]]);
    expect(svg).toContain("<svg");
    expect(svg).not.toMatch(/NaN|Infinity|<rect/);
    expect(svg).toContain("day 2026-01-03");
  });
  it("rejects duplicate dates and impossible or missing prices", () => {
    const row = ["2026-01-03", "10", "11", "9", "10"];
    for (const data of [[row, row], [[...row.slice(0, 4), "12"]], [["2026-01-03", "", "11", "9", "10"]]]) {
      expect(draw("candlestick", data)).not.toContain("<svg");
    }
  });
});

describe("weighted flows", () => {
  it("combines repeated links and shows the drop between input and output", () => {
    const svg = draw("sankey", [
      ["Ads", "Visits", "4"],
      ["Ads", "Visits", "6"],
      ["Visits", "Sales", "2"],
    ]);
    expect(svg.match(/<path /g)).toHaveLength(2);
    expect(svg).toContain("Ads → Visits · 10");
    expect(svg).toContain("Visits received 10 and sent 2");
    expect(svg).toContain("10 → 2");
    const heights = Array.from(svg.matchAll(/<rect [^>]*height="([\d.]+)"/g), (m) => Number(m[1]));
    expect(heights[1]).toBeCloseTo(heights[2]! * 5);
  });
  it("routes links past other nodes and renders outside labels only as text", () => {
    const svg = draw("sankey", [
      ["__proto__", "<script>", "3"],
      ["__proto__", "Review", "5"],
      ["Review", "<script>", "4"],
    ]);
    expect(svg).not.toMatch(/NaN|Infinity|<script>/);
    expect(svg).toContain("__proto__ → &lt;script&gt; · 3");
    expect(svg.match(/<rect /g)).toHaveLength(3);
    expect(svg.match(/<path /g)).toHaveLength(3);
  });
  it("rejects cycles, absent targets and nonpositive values", () => {
    for (const data of [
      [
        ["A", "B", "3"],
        ["B", "A", "1"],
      ],
      [["A", "A", "3"]],
      [["A", "", "3"]],
      [["A", "B", "-2"]],
      [["A", "B", "0"]],
      [["A", "B", "3px"]],
    ]) {
      const result = draw("sankey", data);
      expect(result).not.toContain("<svg");
      expect(result).toContain("positive amounts");
    }
  });
  it("falls back for unreadable geometry and excessive input sizes", () => {
    const pairs = [
      ["A", "B", "1"],
      ["A", "C", "1000000"],
    ];
    expect(draw("sankey", pairs)).toContain("too dense");
    expect(draw("sankey", Array(101).fill(["A", "B", "4"]))).not.toContain("<svg");
    expect(draw("gantt", Array(61).fill(["A", "2024-01-01", "2024-01-03"]))).not.toContain("<svg");
    expect(draw("candlestick", Array(121).fill(["2024-01-01", "2", "3", "1", "3"]))).not.toContain("<svg");
  });
});

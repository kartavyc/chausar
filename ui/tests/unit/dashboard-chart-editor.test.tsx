import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { chartKinds, type ChartData } from "@/features/chat/chart-data";
import { ChartFields, ManualChart, chartDraft } from "@/features/dashboards/chart-editor";
import { prefs } from "@/kit/prefs";

const examples: Record<ChartData["kind"], string> = {
  bar: "Stage,Count\nFirst,3.20",
  line: "Day,Total\nMonday,3.20",
  area: "Day,Total\nMonday,3.20",
  pie: "Stage,Count\nFirst,3.20",
  funnel: "Stage,Count\nFirst,3.20",
  gauge: "Count,Target\n3.20,5",
  radar: "Stage,Count\nFirst,3.20\nSecond,2\nThird,1",
  heatmap: "Date,Count\n2026-12-28,3.20",
  scatter: "X,Y,Label\n3.20,5,First",
  candlestick: "Date,Open,High,Low,Close\n2026-12-28,3.20,5,1,4",
  gantt: 'Task,Start,End\n"Draft, review",2026-12-26,2026-12-28',
  sankey: "From,To,Count\nFirst,Second,3.20",
};

it.each(chartKinds)("previews %s using the chart library's validated cells", (kind) => {
  const w = { kind: "chart", title: "Fixture", options: { chart: kind, csv: examples[kind], unit: " kg " } };
  expect(chartDraft(w)).toMatchObject({ kind, title: "Fixture", unit: "kg" });
});

it("keeps the editor's type and settings authoritative and rejects malformed cells", () => {
  const draft = (csv: string, settings = {}) =>
    chartDraft({ kind: "chart", title: "Fixture", options: { chart: "bar", csv, ...settings } });

  expect(draft("Stage,Count\nFirst,Infinity")).toBeNull();
  expect(draft('Stage,Count\n"Unclosed,1')).toBeNull();
  expect(draft("Stage,Count\nFirst,1" + " ".repeat(48000))).toBeNull();
  expect(draft("type: gauge\nCount,Target\n3,5")).toBeNull();
  expect(draft("Stage,Count,Plan\nFirst,2,3", { horizontal: true })).toBeNull();
  expect(draft("Stage,Count\nFirst,2", { horizontal: true })).toMatchObject({ horizontal: true });
  expect(draft("Stage,Count,Plan\nFirst,2,3", { stacked: true })).toMatchObject({ stacked: true });
  expect(draft("Heading: first,Count\nEntry,3.20")).toMatchObject({ header: ["Heading: first", "Count"] });
});

it("prints exact, escaped cells when the timeline falls back to a table", () => {
  const html = renderToStaticMarkup(
    <ManualChart
      printing
      w={{ kind: "chart", title: "Fixture" }}
      data={{
        spec: {
          type: "table",
          plot: { kind: "gantt", title: "", unit: "", horizontal: false, stacked: false },
          columns: ["Task", "Start", "End", "Group"].map((label, i) => ({ key: `c${i}`, label })),
          rows: [{ c0: "<script>", c1: "2026-12-28", c2: "2026-12-26", c3: "3.20" }],
        },
      }}
    />,
  );
  expect(html).toContain('<table aria-label="Fixture">');
  expect(html).toContain("&lt;script&gt;");
  expect(html).toContain("<td>3.20</td>");
  expect(html).not.toContain("<svg");
});

it("labels the actual editor controls and invalid data in Hindi", () => {
  const original = prefs.get();
  prefs.set((p) => ({ ...p, language: "hi" }));
  try {
    const html = renderToStaticMarkup(
      <ChartFields
        w={{ kind: "chart", title: "चार्ट", options: { chart: "gauge", csv: "A,B\n8,0" } }}
        change={() => {}}
      />,
    );
    expect(html).toContain("चार्ट का प्रकार");
    expect(html).toContain("चार्ट के आँकड़े (CSV)");
    expect(html).toContain("इस प्रकार के चार्ट के लिए कॉलम, पंक्तियाँ और मान जाँचें।");
    expect(html).toContain('aria-invalid="true"');
  } finally {
    prefs.set(() => original);
  }
});

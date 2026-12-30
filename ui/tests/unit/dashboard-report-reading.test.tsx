import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { changedSpan, SourceChanges, sourceOf } from "@/features/dashboards/report-history";
import { PreviewNote, chartWords, downloadReport } from "@/features/dashboards/report-reading";
import { reportRows } from "@/features/dashboards/report-rows";
import { csv } from "@/kit/view/cells";
import { prefs } from "@/kit/prefs";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  prefs.set((p) => ({ ...p, language: "en" }));
});

it("sorts whole rupee columns with Indian grouping, Devanagari digits and exact paise without rewriting cells", () => {
  const amounts = [
    "₹1,20,000",
    "₹99,999.99",
    "₹१२.५०",
    "INR 12.09",
    "−₹100",
    "₹9,00,00,00,00,00,00,000.01",
    "₹9,00,00,00,00,00,00,000",
  ];
  const table = { caption: "दिसंबर", columns: ["रकम"], rows: amounts.map((text) => [text]) };
  expect(reportRows(table, "", { column: 0, desc: false }).flat()).toEqual(
    [4, 3, 2, 1, 0, 6, 5].map((i) => amounts[i]),
  );
  expect(reportRows(table, "१२.", { column: 0, desc: true }).flat()).toEqual(["₹१२.५०", "INR 12.09"]);
  expect(table.rows.flat()).toEqual(amounts);
});

it("downloads only sorted matches with a safe Hindi filename, UTF-8 and literal spreadsheet cells", async () => {
  const table = {
    caption: "Stock",
    columns: ["=शाखा", "रकम"],
    rows: [
      ["=2+3", "₹1,20,000"],
      ["Hidden", "₹3"],
      ["+3", "₹9,999"],
    ],
  };
  const rows = reportRows(table, "+3", { column: 1, desc: false });
  const text = csv(table.columns, rows);
  expect(text).toEqual('"\'=शाखा","रकम"\r\n"\'+3","₹9,999"\r\n"\'=2+3","₹1,20,000"\r\n');
  const link = { click: vi.fn(), download: "" };
  vi.useFakeTimers();
  vi.stubGlobal("document", { createElement: () => link });
  const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:report");
  const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  downloadReport("../दुकान", 4, text, "csv");
  expect(link.download).toBe("दुकान-v4.csv");
  expect(link.click).toHaveBeenCalledOnce();
  const blob = create.mock.calls[0]![0] as Blob;
  expect(blob.type).toBe("text/csv;charset=utf-8");
  expect(await blob.text()).toBe(text);
  vi.runAllTimers();
  expect(revoke).toHaveBeenCalledWith("blob:report");
});

it("checks source-only edits, empty insertions and title changes as literal text", () => {
  expect(changedSpan("A\nB", "A\nC\nB")).toEqual({ line: 2, before: [], after: ["C"] });
  expect(changedSpan("A\nC\nB", "A\nB")).toEqual({ line: 2, before: ["C"], after: [] });
  const before = { title: "Shop", body: "<h2>रकम</h2>", format: "html" };
  const after = { ...before, title: "New", body: "<h2 onclick='outside()'>रकम</h2>" };
  const result = renderToStaticMarkup(<SourceChanges before={before} after={after} from="Old" to="New" />);
  expect(result).toContain("&lt;h2 onclick=");
  expect(result).not.toContain("<h2");
  expect(
    sourceOf({ title: "List", widgets: [{ kind: "report", title: "List", options: { format: "html" } }] }),
  ).toBeUndefined();
  expect(
    renderToStaticMarkup(<SourceChanges before={before} after={before} from="Old" to="New" />),
  ).toContain("unchanged");
});

it("keeps discarded content out of warnings and supplies a Hindi fallback for charts with no labels", () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const safe = renderToStaticMarkup(
    <PreviewNote result={{ omitted_styles: 3, omitted_actions: "hidden" }} />,
  );
  expect(safe).toContain("सजावट की सेटिंग (3)");
  expect(safe).not.toContain("hidden");
  expect(renderToStaticMarkup(<PreviewNote result={{ html: "old engine" }} />)).toBe("");
  const svg = { getAttribute: () => null, querySelector: () => null, querySelectorAll: () => [] };
  expect(chartWords(svg as unknown as Element)).toContain("चार्ट का विवरण नहीं है");
  expect(
    chartWords({
      ...svg,
      getAttribute: () => "Tea",
      querySelectorAll: () => [{ textContent: "12 packs" }],
    } as unknown as Element),
  ).toBe("Tea · 12 packs");
});

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { printReport, PrintTable } from "@/features/dashboards/print-content";
import { renderedReport } from "@/features/dashboards/report-data";

afterEach(() => vi.unstubAllGlobals());

it("renders all table rows with the viewer's cell formatting", () => {
  const rows = Array.from({ length: 120 }, (_, i) => i + 1);
  const html = renderToStaticMarkup(
    <PrintTable
      label="Stock"
      rows={rows}
      id={(row) => row}
      columns={[{ id: "count", title: "Count", align: "right", cell: (row) => `${row} items` }]}
    />,
  );
  expect(html).toContain('<thead><tr><th scope="col" class="text-right">Count</th></tr></thead>');
  expect(html.match(/<td/g)).toHaveLength(120);
  expect(html).toContain('<td class="text-right">120 items</td>');
});

it("rebuilds report text and table tags without importing source elements or attributes", () => {
  const text = (nodeValue: string) => ({ nodeType: 3, nodeValue });
  const element = (localName: string, ...childNodes: object[]) => ({
    nodeType: 1,
    namespaceURI: "http://www.w3.org/1999/xhtml",
    localName,
    childNodes,
    attributes: { onclick: "run()", style: "display:none" },
  });
  const table = element("table", element("tbody", element("tr", element("td", text("A < B")))));
  const article = element("article", element("h2", text("Stock")), table, element("script", text("run()")));
  const querySelector = vi.fn().mockReturnValueOnce(article).mockReturnValue(null);
  const template = { innerHTML: "", content: { querySelector } };
  vi.stubGlobal("document", { createElement: vi.fn().mockReturnValue(template) });

  const response = renderedReport({ version: 2, html: "rendered report" });
  expect(response?.version).toBe(2);
  const html = renderToStaticMarkup(printReport(response!.html));
  expect(template.innerHTML).toBe("rendered report");
  expect(querySelector).toHaveBeenCalledWith("article.report-body");
  expect(html).toBe(
    '<article class="dashboard-print-report" dir="auto"><h2>Stock</h2><table><tbody><tr><td>A &lt; B</td></tr></tbody></table></article>',
  );
  expect(printReport("missing report")).toBeNull();
  expect(renderedReport({ version: "2", html: "stale" })).toBeUndefined();
});

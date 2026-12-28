import { createElement, type ReactNode } from "react";
import type { Column } from "@/kit/table";

/** Use the viewer's cell formatters with all rows in normal document flow. */
export function PrintTable<R>({
  label,
  rows,
  id,
  columns,
}: {
  label: string;
  rows: R[];
  id: (row: R, index: number) => string | number;
  columns: Column<R>[];
}) {
  return (
    <table aria-label={label}>
      <thead>
        <tr>
          {columns.map((c) => (
            <th key={c.id} scope="col" className={c.align === "right" ? "text-right" : undefined}>
              {c.title}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((row, index) => (
          <tr key={id(row, index)}>
            {columns.map((c) => (
              <td key={c.id} className={c.align === "right" ? "text-right" : undefined}>
                {c.cell(row)}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

const blocks = new Set(
  (
    "section article header footer aside div span p h1 h2 h3 h4 h5 h6 figure figcaption blockquote pre " +
    "strong b em i code kbd samp var mark del ins u s small sub sup abbr cite q time bdi ol ul li dl dt dd " +
    "table thead tbody tfoot tr th td caption colgroup"
  ).split(" "),
);
const empty = new Set(["br", "hr", "wbr", "col"]);

function reportNode(node: Node, key: number): ReactNode {
  if (node.nodeType === 3) return node.nodeValue;
  if (node.nodeType !== 1) return null;
  const el = node as Element;
  if (el.namespaceURI !== "http://www.w3.org/1999/xhtml") return null;
  if (empty.has(el.localName)) return createElement(el.localName, { key });
  if (blocks.has(el.localName))
    return createElement(el.localName, { key }, Array.from(el.childNodes, reportNode));
  return null;
}

/** Print needs top-level content so a table can cross sheets. Read the rendered report in an
 * inert template and rebuild its elements from text and fixed tags, without copying attributes. */
export function printReport(html: string) {
  const template = document.createElement("template");
  template.innerHTML = html;
  const article = template.content.querySelector("article.report-body");
  if (!article) return null;
  return (
    <article className="dashboard-print-report" dir="auto">
      {Array.from(article.childNodes, reportNode)}
    </article>
  );
}

import { useMemo, useState } from "react";
import { BookOpen, Download } from "lucide-react";
import { language, t } from "@/i18n";
import { digits } from "./report-rows";
import { Button, Dialog, SearchField, count } from "@/kit";

export function downloadReport(title: string, version: number, text: string, type: "txt" | "csv") {
  const name =
    title
      .replace(/[^\p{L}\p{M}\p{N} -]+/gu, " ")
      .trim()
      .slice(0, 80) || "Chausar";
  const mime = type === "csv" ? "text/csv" : "text/plain";
  const url = URL.createObjectURL(new Blob(["\uFEFF", text], { type: mime + ";charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name + "-v" + version + "." + type;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 30_000);
}

export function staticNote() {
  return t("Saved figures stay as written. Refreshing the dashboard won’t update them.");
}

// Read only fixed numeric diagnostics. Earlier engines returned just the frame.
export function PreviewNote({ result }: { result: unknown }) {
  const values = result as Record<string, unknown> | undefined;
  const total = (n: unknown) => (typeof n === "number" && Number.isSafeInteger(n) && n > 0 ? n : 0);
  const styles = total(values?.omitted_styles);
  const actions = total(values?.omitted_actions);
  if (!styles && !actions) return null;
  return (
    <p role="status" className="rounded-md bg-wait-soft px-3 py-2 text-sm">
      {t("Left out of the preview · Style settings ({styles}) · Actions ({actions})", {
        styles: count(styles),
        actions: count(actions),
      })}
      {language() === "hi" ? "। " : ". "}
      {t("The source keeps them. Check the visible figures and labels before using this report.")}
    </p>
  );
}

export function chartWords(el: Element) {
  const label = el.getAttribute("aria-label")?.trim() || el.querySelector("title")?.textContent?.trim();
  const description = el.querySelector("desc")?.textContent?.trim();
  const labels = Array.from(el.querySelectorAll("text"), (node) => node.textContent?.trim())
    .filter(Boolean)
    .join(" · ");
  return (
    [...new Set([label, description, labels].filter(Boolean))].join(" · ") ||
    t("Chart without a description. Check the original report.")
  );
}

// The inert template never becomes part of the app. Preserve line boundaries,
// numbered steps, table cells and chart labels in the same text the owner saves.
export function readingText(html: string) {
  const template = document.createElement("template");
  template.innerHTML = html;
  const article = template.content.querySelector("article.report-body");
  if (!article) return "";
  for (const el of article.querySelectorAll("script,style,template,iframe,object,form")) el.remove();
  for (const svg of article.querySelectorAll("svg")) svg.replaceWith("\n" + chartWords(svg) + "\n");
  for (const list of article.querySelectorAll("ol,ul")) {
    let n = Number(list.getAttribute("start") ?? 1);
    for (const li of list.children) {
      if (li.localName === "li") li.prepend(list.localName === "ol" ? n++ + ". " : "• ");
    }
  }
  for (const cell of article.querySelectorAll("td,th")) {
    if (cell.nextElementSibling) cell.after("  |  ");
  }
  for (const line of article.querySelectorAll(
    "h1,h2,h3,h4,h5,h6,p,section,article,main,aside,header,footer,div,figcaption,blockquote,pre,li,dt,dd,tr,caption,br,hr",
  )) {
    if (line.localName !== "br") line.before("\n");
    line.after("\n");
  }
  return article.textContent
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .join("\n");
}

export function ReadReport({
  html,
  title,
  version,
  allowDownload,
}: {
  html: string;
  title: string;
  version: number;
  allowDownload: boolean;
}) {
  const [open, show] = useState(false);
  const [search, find] = useState("");
  const text = useMemo(() => (open ? readingText(html) : ""), [open, html]);
  const term = digits(search.trim());
  const lines = term ? text.split("\n").filter((line) => digits(line).includes(term)) : [];
  const stamp = t("Dashboard version {n}", { n: version });
  return (
    <>
      <Button
        size="sm"
        icon={BookOpen}
        onClick={() => {
          find("");
          show(true);
        }}
      >
        {t("Read as text")}
      </Button>
      {open && (
        <Dialog
          open
          width="lg"
          title={title}
          about={stamp + " · " + staticNote()}
          onOpenChange={show}
          actions={
            allowDownload && (
              <Button
                icon={Download}
                disabled={!text || !!term}
                onClick={() =>
                  downloadReport(title, version, [title, stamp, staticNote(), text].join("\n\n"), "txt")
                }
              >
                {t("Download report text")}
              </Button>
            )
          }
        >
          <div className="space-y-3 text-sm">
            <p className="text-fg2">
              {t(
                "A text copy leaves out the layout and shows chart labels. Check the original for merged cells.",
              )}{" "}
              {allowDownload && t("This page only. The text file has no passcode.")}
            </p>
            <SearchField value={search} onChange={find} placeholder={t("Find a line in this report")} />
            {term && (
              <p role="status">
                {t("Matching lines · {n}", { n: count(lines.length) })}{" "}
                {allowDownload && t("Clear the search to download the full text.")}
              </p>
            )}
            <div
              key={term}
              className="max-h-[50dvh] overflow-y-auto rounded-lg border border-line p-4 text-base leading-relaxed whitespace-pre-wrap wrap-anywhere"
              tabIndex={0}
              dir="auto"
            >
              {term ? lines.join("\n") : text}
            </div>
          </div>
        </Dialog>
      )}
    </>
  );
}

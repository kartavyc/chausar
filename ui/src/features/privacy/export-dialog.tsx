/**
 * Everything Chausar holds about one person, as the file they may ask for. It says in plain words
 * what is in it and where it came from, what is left out on purpose and why, and what has not been
 * looked at yet. The file is saved twice: a page a person can read, and the same as data beside it.
 */
import { Download } from "lucide-react";
import { useOp } from "@/engine";
import { date, Button, Dialog, Load } from "@/kit";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";

/** The menu line beside "Forget this person". */
export const exportLabel = () => t("Everything held about this person");

type Item = { kind: string; at?: number | null; content: Record<string, unknown> };
type Counted = { what: string; count: number; why: string };
type Rec = { record: { id: string; title?: string; type?: string; created_at?: number }; history: unknown[] };
export type HeldFile = {
  subject: string;
  made_at: number;
  records: Rec[];
  related: Rec[];
  items: Item[];
  left_out: Counted[];
  not_looked_at: { part: string; what: string }[];
  not_in_this_file: string[];
  note: string;
};

/** How many of each kind of thing, in the reader's words. */
function kinds(items: Item[]): string[] {
  const n = (k: string) => items.filter((i) => i.kind === k).length;
  const lines: [number, string, string][] = [
    [n("message"), "One message with them", "{n} messages with them"],
    [n("conversation"), "One conversation they are in", "{n} conversations they are in"],
    [n("contact") + n("address"), "One way of reaching them", "{n} ways of reaching them"],
    [n("calendar entry"), "One calendar entry they are on", "{n} calendar entries they are on"],
  ];
  const known = new Set(["message", "conversation", "contact", "address", "calendar entry"]);
  const other = items.filter((i) => !known.has(i.kind)).length;
  lines.push([other, "One other thing about them", "{n} other things about them"]);
  return lines.filter(([c]) => c > 0).map(([c, one, many]) => tn(c, one, many));
}

const esc = (s: unknown) =>
  String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
/** An engine sentence the said list does not find (a fixed list of its own): Hindi from this area. */
export const words = (s: string) => t(said(s));
const show = (v: unknown) => (typeof v === "string" ? v : JSON.stringify(v, null, 1));

/** The page a person can read: every part in words, nothing left in code. */
export function readable(f: HeldFile, name: string): string {
  const sec = (title: string, body: string) => (body ? `<h2>${esc(title)}</h2>${body}` : "");
  const rec = (r: Rec) =>
    `<li><b>${esc(r.record.title ?? r.record.id)}</b>${r.record.type ? ` (${esc(r.record.type)})` : ""}<pre>${esc(
      show((r.record as { fields?: unknown }).fields ?? {}),
    )}</pre>${tn(r.history.length, "One change", "{n} changes")}</li>`;
  const item = (i: Item) =>
    `<li><b>${esc(i.kind)}</b>${i.at ? `, ${esc(date(i.at))}` : ""}<pre>${esc(show(i.content))}</pre></li>`;
  const counted = (l: Counted) => `<li><b>${esc(said(l.what))}</b>: ${l.count}. ${esc(said(l.why))}</li>`;
  return `<!doctype html><html><head><meta charset="utf-8"><title>${esc(
    t("Everything held about {name}", { name }),
  )}</title><style>body{font-family:system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;line-height:1.5}pre{white-space:pre-wrap;font-size:.85rem;background:#f5f5f4;padding:.5rem}</style></head><body>
<h1>${esc(t("Everything held about {name}", { name }))}</h1>
<p>${esc(said(f.note))}</p><p>${esc(t("Made on {day}", { day: date(f.made_at) }))}</p>
${sec(t("Their records"), f.records.length ? `<ul>${f.records.map(rec).join("")}</ul>` : "")}
${sec(t("Records linked to them"), f.related.length ? `<ul>${f.related.map(rec).join("")}</ul>` : "")}
${sec(t("Messages, contacts and calendar"), f.items.length ? `<ul>${f.items.map(item).join("")}</ul>` : "")}
${sec(t("Left out on purpose"), f.left_out.length ? `<ul>${f.left_out.map(counted).join("")}</ul>` : "")}
${sec(
  t("Not looked at yet"),
  f.not_looked_at.length
    ? `<ul>${f.not_looked_at.map((p) => `<li>${esc(words(p.what))}</li>`).join("")}</ul>`
    : "",
)}
${sec(t("Not in this file"), `<ul>${f.not_in_this_file.map((s) => `<li>${esc(words(s))}</li>`).join("")}</ul>`)}
</body></html>`;
}

function download(text: string, type: string, file: string) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([text], { type }));
  a.download = file;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

export function ExportDialog({
  subject,
  name,
  onClose,
  onForget,
}: {
  subject: string;
  name: string;
  onClose: () => void;
  /** Offered only to those who may forget. */
  onForget?: () => void;
}) {
  const file = useOp("privacy.export", { subject });
  const f = file.data as HeldFile | undefined;
  const save = () => {
    if (!f) return;
    const base = name.replaceAll(/[\\/:*?"<>|]+/g, " ").trim() || "person";
    download(readable(f, name), "text/html", `${base}.html`);
    download(JSON.stringify(f, null, 2), "application/json", `${base}.json`);
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Everything held about {name}", { name })}
      about={t("One file to give them when they ask: a page to read, with the same as data beside it.")}
      width="md"
      actions={
        <>
          {onForget && (
            <Button kind="plain" onClick={onForget}>
              {t("Forget them")}
            </Button>
          )}
          <Button kind="primary" icon={Download} disabled={!f} onClick={save}>
            {t("Save the file")}
          </Button>
        </>
      }
    >
      <Load query={file}>
        {(d) => {
          const out = d as HeldFile;
          return (
            <div className="flex flex-col gap-4 text-sm">
              <section>
                <h3 className="mb-1 font-medium">{t("In the file")}</h3>
                <ul className="list-disc pl-5 text-fg2">
                  <li>
                    {tn(
                      out.records.length,
                      "Their record, with every change made to it",
                      "Their {n} records, with every change made to them",
                    )}
                  </li>
                  {out.related.length > 0 && (
                    <li>
                      {tn(
                        out.related.length,
                        "One record linked to them, such as an invoice or an order, with its changes",
                        "{n} records linked to them, such as invoices or orders, with their changes",
                      )}
                    </li>
                  )}
                  {kinds(out.items).map((l) => (
                    <li key={l}>{l}</li>
                  ))}
                </ul>
              </section>
              {out.left_out.length > 0 && (
                <section>
                  <h3 className="mb-1 font-medium">{t("Left out on purpose")}</h3>
                  <ul className="flex flex-col gap-2">
                    {out.left_out.map((l) => (
                      <li key={l.what}>
                        <p>
                          {said(l.what)}: {l.count}
                        </p>
                        <p className="text-fg2 text-pretty">{said(l.why)}</p>
                      </li>
                    ))}
                  </ul>
                </section>
              )}
              {out.not_looked_at.length > 0 && (
                <section>
                  <h3 className="mb-1 font-medium">{t("Not looked at yet")}</h3>
                  <p className="mb-1 text-fg2">
                    {t("These parts of Chausar may hold something about them, and are not in the file yet:")}
                  </p>
                  <ul className="list-disc pl-5 text-fg2">
                    {out.not_looked_at.map((p) => (
                      <li key={p.part}>{words(p.what)}</li>
                    ))}
                  </ul>
                </section>
              )}
              <section>
                <h3 className="mb-1 font-medium">{t("Not in this file")}</h3>
                <ul className="list-disc pl-5 text-fg2">
                  {out.not_in_this_file.map((s) => (
                    <li key={s}>{words(s)}</li>
                  ))}
                </ul>
              </section>
            </div>
          );
        }}
      </Load>
    </Dialog>
  );
}

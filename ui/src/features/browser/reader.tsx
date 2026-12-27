import { BookOpen, Download, RefreshCw, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { asError, useCall, useHas, type EngineError, type Output } from "@/engine";
import { locale, t, tn } from "@/i18n";
import { Button, CopyButton, Dialog, ErrorNote, IconButton, Input, Waiting, cx } from "@/kit";

type Page = Output<"browser.reader">;

// The only Markdown syntax in an export should be our own heading markers.
function download(page: Page) {
  const escape = (s: string) =>
    s
      .replace(/[\\\x60*_{}[\]()#!|~+-]/g, "\\$&")
      .replace(/^(\d+)\./, "$1\\.")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  const rows = [
    escape(page.site) + " · " + new Date(page.captured_at).toISOString(),
    ...page.blocks.map(({ level, text }) => (level ? "#".repeat(level) + " " : "") + escape(text)),
  ];
  if (page.truncated) rows.push(t("Only part of the page is included."));
  const a = document.createElement("a");
  const url = URL.createObjectURL(
    new Blob([rows.join("\n\n") + "\n"], { type: "text/markdown;charset=utf-8" }),
  );
  a.href = url;
  a.download = "Chausar-" + page.site.replace(/[^a-z0-9.-]/gi, "_").slice(0, 80) + ".md";
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 30000);
}

type Pause = (reading: boolean) => void;
export function ReaderButton({ tab, compact, pause }: { tab: string; compact?: boolean; pause: Pause }) {
  const has = useHas("browser.reader");
  const [open, set] = useState(false);
  if (!has) return null;
  return (
    <>
      {compact ? (
        <IconButton label={t("Read page")} icon={BookOpen} onClick={() => set(true)} />
      ) : (
        <Button size="sm" icon={BookOpen} onClick={() => set(true)}>
          {t("Read page")}
        </Button>
      )}
      {open && <Reader tab={tab} pause={pause} close={() => set(false)} />}
    </>
  );
}

type Reading = { page: Page } | { error: EngineError };
// Private page text belongs only to this open dialog. Do not retain it in the shared query
// cache, poll the page or forward its contents to a conversation.
function Reader({ tab, close, pause }: { tab: string; close: () => void; pause: Pause }) {
  const call = useCall();
  const [read, setRead] = useState<Reading>();
  const [revision, set] = useState(0);
  const [filter, search] = useState("");
  useEffect(() => () => pause(false), [pause]);
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    void call("browser.reader", { tab }, signal).then(
      (page) => {
        if (signal.aborted) return;
        setRead({ page });
        // Stop only this viewer once capture finishes. Other viewers and the agent keep working.
        pause(true);
      },
      (e: unknown) => {
        if (!signal.aborted) setRead({ error: asError(e) });
      },
    );
    return () => controller.abort();
  }, [call, tab, revision, pause]);
  function refresh() {
    setRead(undefined);
    set((x) => x + 1);
  }
  const page = read && "page" in read ? read.page : undefined;
  const q = filter.trim().toLowerCase();
  const blocks = page?.blocks.filter((b) => b.text.toLowerCase().includes(q)) ?? [];
  return (
    <Dialog
      open
      width="lg"
      title={t("Page reader")}
      onOpenChange={(o) => !o && close()}
      actions={
        <>
          <Button icon={RefreshCw} disabled={!read} onClick={refresh}>
            {t("Read again")}
          </Button>
          {page && page.blocks.length > 0 && (
            <Button kind="primary" icon={Download} onClick={() => download(page)}>
              {t("Download article")}
            </Button>
          )}
        </>
      }
    >
      {!read && <Waiting />}
      {read && "error" in read && <ErrorNote error={read.error} />}
      {page && (
        <div className="grid min-w-0 gap-3">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-fg2">
            <bdi className="truncate font-medium text-fg">{page.site}</bdi>
            <span>
              ·{" "}
              {new Date(page.captured_at).toLocaleTimeString(locale(), {
                hour: "numeric",
                minute: "2-digit",
              })}
            </span>
            <span className="grow" />
            {blocks.length > 0 && (
              <CopyButton
                text={blocks.map((b) => b.text).join("\n\n")}
                label={q ? t("Copy matching text") : t("Copy article")}
              />
            )}
          </div>
          {page.blocks.length > 0 ? (
            <>
              <div className="flex items-center gap-2">
                <Search size={16} className="shrink-0 text-fg2" />
                <Input
                  type="search"
                  aria-label={t("Find in article")}
                  placeholder={t("Find in article")}
                  value={filter}
                  onChange={(e) => search(e.target.value)}
                />
              </div>
              {q && (
                <span role="status" className="text-sm text-fg2">
                  {tn(blocks.length, "One matching passage", "{n} matching passages")}
                </span>
              )}
              {page.truncated && (
                <p role="status" className="font-medium">
                  {t("Only part of the page is included.")}
                </p>
              )}
              <article
                key={q}
                className="max-h-[42vh] min-w-0 space-y-3 overflow-auto overscroll-contain rounded-lg border border-line bg-inner px-5 py-4 leading-relaxed select-text wrap-anywhere"
                tabIndex={0}
              >
                {blocks.map(({ level, text }, i) =>
                  level ? (
                    <div
                      key={i}
                      dir="auto"
                      role="heading"
                      aria-level={level}
                      className={cx(
                        "font-semibold tracking-tight",
                        level === 1 ? "text-xl" : "text-lg",
                        i > 0 && "pt-2",
                      )}
                    >
                      {text}
                    </div>
                  ) : (
                    <p key={i} dir="auto" className="text-base leading-7">
                      {text}
                    </p>
                  ),
                )}
                {!blocks.length && <p>{t("No matching text. Try a shorter search.")}</p>}
              </article>
            </>
          ) : (
            <p>{t("No readable article found. You can still view the live page.")}</p>
          )}
          <p className="text-sm text-fg2">
            {t("This copy stays here while the tab keeps running. Forms and embedded pages are left out.")}
          </p>
        </div>
      )}
    </Dialog>
  );
}

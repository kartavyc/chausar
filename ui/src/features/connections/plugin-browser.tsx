import { ArrowLeft, ChevronRight, FolderOpen } from "lucide-react";
import { useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, SearchField, Waiting } from "@/kit";
import { AppMark } from "./app-mark";
import type { PluginPlan } from "./plugin-file";
import { preset, previous, type Folder, type Skip } from "./plugin-folder";

function why(code: Skip) {
  switch (code) {
    case "format":
      return t("Unreadable or unsupported files");
    case "size":
      return t("Over 128 KB");
    case "access":
      return t("Other sign-in methods");
    case "collection":
      return t("Bundles with skills or multiple tools");
    case "local":
      return t("Needs a local program");
    case "address":
      return t("Private or unsupported addresses");
    case "same":
      return t("Duplicate tools");
    case "conflict":
      return t("Conflicting settings for one address");
  }
}

function access(p: PluginPlan) {
  if (p.login) return p.fields.length ? t("Browser or key") : t("Browser sign-in");
  return p.fields.length ? t("Access key") : t("Check after adding");
}

type Filter = "all" | "web" | "key" | "added";

export function PluginBrowser({
  folder,
  choose,
  reset,
}: {
  folder: Folder;
  choose: (p: PluginPlan, button: HTMLButtonElement) => void;
  reset: () => void;
}) {
  const [term, search] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [count, show] = useState(12);
  const list = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const words = term.trim().toLowerCase().split(/\s+/);
  const matches = folder.plans.flatMap((plan) => {
    const existing = list.data && previous(list.data, plan);
    if (
      (filter === "added" && !existing) ||
      (filter === "key" && !plan.fields.length) ||
      (filter === "web" && !plan.login)
    )
      return [];
    const item = preset(plan);
    const label = item?.name ?? plan.host;
    const text = [label, plan.url, item?.keywords].join(" ").toLowerCase();
    return words.every((word) => text.includes(word)) ? [{ plan, existing, label }] : [];
  });
  const choices: [Filter, string][] = [
    ["all", t("All")],
    ["web", t("Browser sign-in")],
    ["key", t("Access key")],
    ["added", t("Already added")],
  ];
  const skipped = [...folder.skipped.values()].reduce((a, b) => a + b, 0);
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 font-medium">
          <FolderOpen size={17} aria-hidden />
          {t("{n} web tools", { n: folder.plans.length })}
        </div>
        <Button size="sm" kind="ghost" icon={ArrowLeft} onClick={reset}>
          {t("Change source")}
        </Button>
      </div>
      {skipped > 0 && (
        <details className="rounded-lg bg-wash px-3 py-2 text-sm text-fg2">
          <summary className="cursor-pointer">{t("{n} files skipped", { n: skipped })}</summary>
          <ul className="mt-1 space-y-1">
            {[...folder.skipped].map(([key, n]) => (
              <li key={key} className="flex justify-between gap-2">
                <span>{why(key)}</span>
                <span className="nums">{n}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
      {!folder.plans.length ? (
        <p role="status">{t("No supported web tools. Choose a different folder or a single file.")}</p>
      ) : (
        <>
          <SearchField
            autoFocus
            value={term}
            onChange={(v) => {
              search(v);
              show(12);
            }}
            placeholder={t("Find a tool or website")}
            autoComplete="off"
          />
          <div className="flex flex-wrap items-center gap-1.5">
            {choices.map(([key, label]) => (
              <button
                key={key}
                type="button"
                aria-pressed={filter === key}
                className="min-h-8 rounded-full bg-wash px-3 text-sm font-medium text-fg2 hover:bg-press aria-pressed:bg-fg aria-pressed:text-surface touch:min-h-10"
                onClick={() => {
                  setFilter(key);
                  show(12);
                }}
              >
                {label}
              </button>
            ))}
          </div>
          {list.error ? (
            <ErrorNote error={list.error} onRetry={() => void list.refetch()} />
          ) : !list.data ? (
            <Waiting />
          ) : (
            <>
              <div className="text-sm text-mute" role="status">
                {matches.length
                  ? t("Showing {shown} of {total}", {
                      shown: Math.min(count, matches.length),
                      total: matches.length,
                    })
                  : t("No matches. Try another name or filter.")}
              </div>
              <div className="divide-y divide-line">
                {matches.slice(0, count).map(({ plan, existing, label }) => (
                  <button
                    key={plan.url}
                    type="button"
                    className="flex w-full items-center gap-3 rounded-lg p-2.5 text-left hover:bg-hover"
                    onClick={(e) => choose(plan, e.currentTarget)}
                  >
                    <AppMark id={label.toLowerCase()} />
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-x-2">
                        <span dir="ltr" className="break-all font-medium">
                          {label}
                        </span>
                        <span className="text-xs text-fg2">
                          {existing ? t("Already added") : access(plan)}
                        </span>
                      </div>
                      <span dir="ltr" className="break-all text-sm text-mute">
                        {plan.url}
                      </span>
                    </div>
                    <ChevronRight className="shrink-0 text-mute" size={16} aria-hidden />
                  </button>
                ))}
              </div>
              {matches.length > count && (
                <Button className="w-full" onClick={() => show((n) => n + 12)}>
                  {t("Show more")}
                </Button>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}

import { type ReactNode, useRef, useState } from "react";
import { ArrowRight } from "lucide-react";
import { t } from "@/i18n";
import { SearchField } from "@/kit";
import { go } from "@/shell/router";
import type { Place } from "./places";
import { goToSetting } from "./target";
import type { SettingName } from "./targets";

type Item = { title: string; id: SettingName; words: string; section: string };
type Result = { id?: string; label: string; section?: string; open: () => void };

export function FindSetting({
  children,
  rows,
  parts,
  places,
}: {
  children: ReactNode;
  rows: readonly Item[];
  parts: { id: string; title: string; words?: string }[];
  places: readonly Place[];
}) {
  const [text, set] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const query = text.trim().normalize().toLowerCase();
  const terms = query.split(/\s+/);
  const matches = (label: string) => {
    const normalized = label.normalize().toLowerCase();
    return terms.every((term) => normalized.includes(term));
  };
  const found: Result[] = [];
  if (query) {
    for (const row of rows) {
      const part = parts.find((p) => p.id === row.section);
      if (!part) continue;
      const label = t(row.title);
      if (matches([label, row.title, row.words, row.id, part.title, t(part.title)].join(" ")))
        found.push({ id: row.id, label, section: t(part.title), open: () => goToSetting(row.id) });
    }
    for (const place of places) {
      const label = t(place.title);
      if (matches([label, place.title, place.words, place.on, t(place.on)].join(" ")))
        found.push({ label, section: t(place.on), open: () => go(place.to) });
    }
    for (const part of parts) {
      if (matches([part.title, t(part.title), part.words].join(" ")))
        found.push({ id: part.id, label: t(part.title), open: () => go("/settings/" + part.id) });
    }
    const priority = (v: Result) => {
      const lower = v.label.normalize().toLowerCase();
      return lower === query || v.id === query
        ? 0
        : lower.startsWith(query)
          ? 1
          : lower.includes(query)
            ? 2
            : 3;
    };
    found.sort((a, b) => priority(a) - priority(b));
  }
  const choose = (r: Result) => {
    set("");
    r.open();
  };
  return (
    <div
      role="search"
      className="flex min-w-0 flex-col gap-3"
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || !text) return;
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          set("");
          input.current?.focus();
          return;
        }
        if (!found.length) return;
        if (e.key === "Enter" && e.target === input.current) {
          e.preventDefault();
          choose(found[0]!);
          return;
        }
        if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
        const buttons = Array.from(list.current?.querySelectorAll("button") ?? []);
        const at = buttons.findIndex((b) => b === e.target);
        const next = e.key === "ArrowDown" ? at + 1 : at === -1 ? buttons.length - 1 : at - 1;
        e.preventDefault();
        if (next < 0 || next >= buttons.length) input.current?.focus();
        else buttons[next]?.focus();
      }}
    >
      <SearchField
        ref={input}
        placeholder={t("Search settings")}
        value={text}
        onChange={(value) => {
          set(value);
          if (!value) input.current?.focus();
        }}
        onKeyDown={(e) => {
          // Let the IME finish its own selection without clearing or opening a result.
          if (e.nativeEvent.isComposing) e.stopPropagation();
        }}
      />
      <div hidden={!!query}>{children}</div>
      {!query ? null : found.length ? (
        <ul ref={list} aria-label={t("Matching settings")} className="flex flex-col gap-1">
          {found.map((r, i) => (
            <li key={i}>
              <button
                className="group flex w-full items-center justify-between gap-1 rounded-md px-2 py-2 text-left hover:bg-hover focus-visible:bg-accent-soft"
                onClick={() => choose(r)}
              >
                <span className="min-w-0 wrap-anywhere">
                  {r.label}
                  {r.section && <span className="block text-xs text-mute">{r.section}</span>}
                </span>
                <ArrowRight className="shrink-0 text-mute" size={14} aria-hidden />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p role="status" className="text-sm text-fg2">
          {t("No matching settings")}
        </p>
      )}
    </div>
  );
}

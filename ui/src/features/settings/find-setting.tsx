import { type ReactNode, useRef, useState } from "react";
import { ArrowRight } from "lucide-react";
import { t } from "@/i18n";
import { SearchField } from "@/kit";
import { go } from "@/shell/router";
import type { Place } from "./places";
import { goToSetting } from "./target";
import type { Destination, SettingName } from "./targets";

type Searchable = Pick<Destination, "title" | "aliases"> & { words?: string };
type Item = Searchable & { id: SettingName; section: string };
type Result = { label: string; section?: string; open: () => void; rank: number };
const normalize = (value: string) => value.normalize().toLowerCase();

export function focusSection(section: HTMLElement | null) {
  section?.focus({ preventScroll: true });
  section?.closest("#page-scroll")?.scrollTo(0, 0);
}

function openPage(id: string) {
  const to = "/settings/" + id;
  if (window.location.pathname + window.location.search !== to) return go(to);
  focusSection(document.getElementById("settings-section"));
}

export function FindSetting({
  children,
  rows,
  parts,
  places,
}: {
  children: ReactNode;
  rows: readonly Item[];
  parts: (Searchable & { id: string })[];
  places: readonly Place[];
}) {
  const [text, set] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const query = normalize(text.trim()).replace(/\s+/g, " ");
  const terms = query.split(" ");
  const found: Result[] = [];
  if (query) {
    function add(item: Searchable, open: () => void, id?: string, parent?: string) {
      const label = t(item.title);
      const section = parent && parent !== item.title ? t(parent) : undefined;
      const titles = [label, item.title].map(normalize);
      const aliases = item.aliases?.map(normalize) ?? [];
      const words = normalize([...titles, ...aliases, item.words, id, parent, section].join(" "));
      if (!terms.every((term) => words.includes(term))) return;
      // Match the intended panel before a control which only mentions it.
      // English names keep their rank when the display language is Hindi.
      const rank =
        titles.includes(query) || id === query || aliases.includes(query)
          ? 0
          : titles.some((title) => title.startsWith(query))
            ? 1
            : titles.some((title) => title.includes(query))
              ? 2
              : 3;
      found.push({ label, section, open, rank });
    }
    for (const row of rows) {
      const part = parts.find((p) => p.id === row.section);
      if (part) add(row, () => goToSetting(row.id), row.id, part.title);
    }
    for (const place of places) add(place, () => go(place.to), undefined, place.on);
    for (const part of parts) add(part, () => openPage(part.id), part.id);
    found.sort((a, b) => a.rank - b.rank);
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

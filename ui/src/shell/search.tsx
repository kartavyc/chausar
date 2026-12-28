/** Find anything, go anywhere, do anything. Opens with Cmd K. `>` shows only things to do. */
import { useQueries } from "@tanstack/react-query";
import { Command as K } from "cmdk";
import { MessageSquare, Play } from "lucide-react";
import { Dialog as D } from "radix-ui";
import { type ReactNode, useDeferredValue, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { OperationInfo } from "@/contracts";
import { opQuery, useEngine, useHas, useOperations, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { cx } from "@/kit/cx";
import { Keys } from "@/kit/keys";
import { panelLook } from "@/kit/overlay";
import { useStore } from "@/kit/store";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { useCan, useMay } from "./role";
import { type Area, useAreas } from "./areas";
import type { Hit } from "./feature";
import { useCommands } from "./commands";
import { finders as extra } from "./finders";
import { ui } from "./layout";
import { OperationDialog } from "./operation";
import { go } from "./router";
import { useWorkspaceSearch } from "./search-workspaces";

const close = () => ui.set((v) => (v.search === false ? v : { ...v, search: false }));

export function SearchDialog() {
  const initial = useStore(ui, (v) => v.search);
  const [op, setOp] = useState<OperationInfo | null>(null);
  const afterClose = useRef<(() => void) | null>(null);
  const returnFocus = useRef<HTMLElement>(null);
  const can = useCan();
  const online = useStatus().state === "online";
  const allowed = !!op && online && can(op.name);
  // The desk is keyed to the active workspace and login.
  useLayoutEffect(() => close, []);
  if (op && !allowed) setOp(null);
  // Only one modal should own Escape and focus. Unmount the search layer
  // immediately when a command opens a review instead of animating both.
  if (allowed && op) return <OperationDialog op={op} onClose={() => setOp(null)} />;
  return (
    <D.Root open={initial !== false} onOpenChange={(o) => !o && close()}>
      <D.Portal>
        <D.Overlay className="anim-fade fixed inset-0 z-40 bg-scrim" />
        <D.Content
          aria-describedby={undefined}
          onOpenAutoFocus={() => {
            afterClose.current = null;
            const active = document.activeElement;
            returnFocus.current = active instanceof HTMLElement ? active : null;
          }}
          onCloseAutoFocus={(e) => {
            e.preventDefault();
            const run = afterClose.current;
            afterClose.current = null;
            if (document.querySelector('[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]'))
              return;
            returnFocus.current?.focus();
            run?.();
          }}
          className={cx(
            panelLook,
            "anim-sheet fixed left-1/2 top-[14vh] z-40 flex max-h-[calc(86dvh-1rem)] w-[min(40rem,calc(100vw-1.5rem))] -translate-x-1/2 flex-col overflow-hidden [--sheet-x:0] [--sheet-y:8px] narrow:top-3 narrow:max-h-[calc(100dvh-1.5rem)]",
          )}
        >
          <D.Title className="sr-only">{t("Search")}</D.Title>
          <Palette
            start={(initial || "").trim()}
            open={initial !== false}
            close={close}
            afterClose={(run) => {
              afterClose.current = run;
            }}
            onOperation={setOp}
          />
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

function Palette({
  start,
  open,
  close,
  afterClose,
  onOperation,
}: {
  start: string;
  open: boolean;
  close: () => void;
  afterClose: (run: () => void) => void;
  onOperation: (o: OperationInfo) => void;
}) {
  const [text, setText] = useState(start);
  const doing = text.startsWith(">");
  const query = (doing ? text.slice(1) : text).trim();
  const areas = useAreas();
  const commands = useCommands();
  const online = useStatus().state === "online";
  const can = useCan();
  const { data: ops } = useOperations();
  const offer = useOfferDraft("new");
  const mayAsk = useMay("messages.send");
  const canAsk = useHas("messages.send") && mayAsk && online;
  const found = useHits(!online || doing ? "" : query, areas);
  const input = useRef<HTMLInputElement>(null);
  const across = useWorkspaceSearch(
    query,
    open && online && !doing && Boolean(window.__CHAUSAR__),
    close,
    () => input.current?.focus(),
  );
  const [page, setPage] = useState({ query: "", count: 6 });
  const limit = page.query === query ? page.count : 6;
  const remoteGroups = [...new Set(across.results.map((hit) => hit.resource.title))];
  // What Enter opens. The first line, also when results arrive late, until the arrows choose another.
  const [chosen, setChosen] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const moved = useRef(false);
  const selection = useRef("");
  const shown = `${query}|${doing}|${found.groups.map((g) => g.hits.map((h) => h.id).join()).join("|")}|${across.results.map((h) => h.id).join()}|${ops?.size ?? 0}`;
  useEffect(() => {
    // New lines are scored and put in order after they mount, so look one frame later.
    const frame = requestAnimationFrame(() => {
      const items = Array.from(list.current?.querySelectorAll("[cmdk-item]") ?? []);
      if (!moved.current || !items.some((item) => item.getAttribute("data-value") === selection.current)) {
        selection.current = items[0]?.getAttribute("data-value") ?? "";
        setChosen(selection.current);
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [shown]);
  const more =
    found.groups.some((g) => g.paginated && g.hits.length > limit) ||
    remoteGroups.some((title) => across.results.filter((hit) => hit.resource.title === title).length > limit);
  const asks = !doing && query.length > 1 && canAsk;
  const pick = (f: () => void) => () => {
    close();
    f();
  };
  return (
    <K
      loop
      shouldFilter
      label={t("Search")}
      className="flex min-h-0 flex-col"
      filter={score}
      value={chosen}
      onValueChange={(value) => {
        selection.current = value;
        setChosen(value);
      }}
      onKeyDown={(e) => {
        if (e.key.startsWith("Arrow")) moved.current = true;
      }}
    >
      <K.Input
        ref={input}
        aria-label={t("Search")}
        value={text}
        onValueChange={(v) => {
          moved.current = false;
          setText(v);
        }}
        placeholder={t("Search, or type > to do something")}
        className="h-12 w-full shrink-0 border-b border-line bg-transparent px-4 text-read outline-none touch:text-[16px]"
      />
      {across.controls}
      <K.List
        ref={list}
        label={t("Search results")}
        className="max-h-[min(26rem,60vh)] overflow-y-auto p-1.5"
      >
        {/* Asking for it is the better answer when nothing matches. */}
        {!asks && (
          <K.Empty className="px-3 py-8 text-center text-fg2">
            {t("Nothing matches “{text}”", { text: query })}
          </K.Empty>
        )}
        {found.groups.map((g) => (
          <Group key={g.key} title={t(g.title)}>
            {g.hits.slice(0, g.paginated ? limit : 6).map((h) => (
              <Item
                key={h.id}
                value={hitValue(g.key, h)}
                words={hitWords(h)}
                icon={<g.icon size={16} strokeWidth={1.75} />}
                sub={h.sub}
                onSelect={pick(() => go(h.to))}
              >
                {h.title}
              </Item>
            ))}
          </Group>
        ))}
        {remoteGroups.map((title) => (
          <Group key={title} title={t("{type} in other workspaces", { type: t(title) })}>
            {across.results
              .filter((h) => h.resource.title === title)
              .toSorted(
                (a, b) => score("hit " + b.id, query, hitWords(b)) - score("hit " + a.id, query, hitWords(a)),
              )
              .slice(0, limit)
              .map((h) => (
                <Item
                  key={h.id}
                  value={"hit workspace " + h.id}
                  words={hitWords(h)}
                  icon={<h.resource.icon size={16} strokeWidth={1.75} />}
                  sub={h.sub}
                  origin={h.origin}
                  onSelect={h.open}
                >
                  {h.title}
                </Item>
              ))}
          </Group>
        ))}
        {!doing && (
          <Group title={t("Go to")}>
            {areas.map((a) => (
              <Item
                key={a.id}
                value={`go ${t(a.title)}`}
                words={[a.title, ...(a.keywords ?? [])]}
                icon={<a.icon size={16} strokeWidth={1.75} />}
                onSelect={pick(() => go(a.path))}
              >
                {t(a.title)}
              </Item>
            ))}
          </Group>
        )}
        {(doing || query.length > 1) && (
          <Group title={t("Do")}>
            {commands
              .filter(
                (c) =>
                  c.id !== "search" &&
                  c.id !== "do" &&
                  (online || !c.needs) &&
                  (!c.available || c.available()),
              )
              .map((c) => (
                <Item
                  key={c.id}
                  value={`do ${t(c.title)}`}
                  words={[c.title, ...(c.keywords ?? [])]}
                  icon={c.icon && <c.icon size={16} strokeWidth={1.75} />}
                  shortcut={c.shortcut}
                  onSelect={pick(() => {
                    if (!c.scope) return c.run({ go });
                    // Let the palette return focus before moving it to a local control.
                    const here = document.querySelector("#main");
                    const url = location.href;
                    afterClose(() => {
                      if (here?.isConnected && location.href === url && (!c.available || c.available()))
                        c.run({ go });
                    });
                  })}
                >
                  {t(c.title)}
                </Item>
              ))}
            {online &&
              [...(ops?.values() ?? [])]
                .filter((o) => can(o.name))
                .map((o) => (
                  <Item
                    key={o.name}
                    value={`op ${o.name}`}
                    words={[o.title, said(o.title), o.name.replaceAll(/[._]/g, " ")]}
                    icon={<Play size={16} strokeWidth={1.75} />}
                    onSelect={pick(() => onOperation(o))}
                  >
                    {said(o.title)}
                  </Item>
                ))}
          </Group>
        )}
        {asks && (
          <K.Group forceMount>
            <Item
              forceMount
              value={`ask ${query}`}
              icon={<MessageSquare size={16} strokeWidth={1.75} />}
              onSelect={pick(() => {
                offer(query);
                go("/chat/new");
              })}
            >
              {t("Ask Chausar: {text}", { text: query })}
            </Item>
          </K.Group>
        )}
      </K.List>
      {more && (
        <button
          type="button"
          className="shrink-0 border-t border-line px-4 py-2 text-left text-sm text-fg2 hover:bg-hover"
          onKeyDown={(event) => {
            if (event.key === "Enter" || event.key === " ") event.stopPropagation();
          }}
          onClick={() => {
            setPage({ query, count: limit + 6 });
            input.current?.focus();
          }}
        >
          {t("Show more")}
        </button>
      )}
      <footer className="flex shrink-0 items-center gap-4 border-t border-line px-4 py-2 text-xs text-mute touch:hidden">
        <span>
          <Keys combo="up" /> <Keys combo="down" /> {t("to move")}
        </span>
        <span>
          <Keys combo="enter" /> {t("to open")}
        </span>
        <span>&gt; {t("to do something")}</span>
      </footer>
    </K>
  );
}

/** Label matches rank above results matched through text the engine didn't return. */
export function score(value: string, search: string, keywords: string[] = []): number {
  const words = search.toLowerCase().replace(/^>/, "").trim().split(/\s+/).filter(Boolean);
  if (!words.length) return value.startsWith("op ") ? 0.1 : 1;
  const hit = value.startsWith("hit ");
  const hay = (
    hit ? keywords.join(" ") : `${value.replace(/^(go|do|op) /, "")} ${keywords.join(" ")}`
  ).toLowerCase();
  const fallback = hit ? 0.2 : 0;
  let total = 0;
  for (const w of words) {
    const at = hay.indexOf(w);
    if (at < 0) return fallback;
    const starts = at === 0 || /[\s._-]/.test(hay[at - 1] ?? "");
    if (!starts && w.length < 3) return fallback;
    total += at === 0 ? 1 : starts ? 0.8 : 0.3;
  }
  const base = total / words.length;
  // An exact or prefix match in a displayed label outranks a match in its preview.
  const label = keywords[0]?.toLowerCase() ?? "";
  const needle = words.join(" ");
  const labelBonus = hit && label.startsWith(needle) ? 1 : 0;
  return value.startsWith("op ") ? base * 0.5 : base + labelBonus;
}

function useHits(query: string, areas: Area[]) {
  const text = useDeferredValue(query);
  const can = useCan();
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const { data: ops } = useOperations();
  const finders =
    query.length < 2 || text.length < 2
      ? []
      : areas
          .flatMap((f) => (f.find ?? []).map((x) => ({ ...x, icon: x.icon ?? f.icon })))
          .concat(extra)
          .filter((f) => ops?.has(f.op) && can(f.op))
          .toSorted((a, b) => Number(a.last ?? false) - Number(b.last ?? false));
  const answers = useQueries({
    queries: finders.map((f) => opQuery(engine, workspace, f.op, f.input(text) as never)),
  });
  const groups = finders
    .flatMap((f, i) => {
      const answer = answers[i];
      if (text !== query || answer?.data === undefined || answer.isError) return [];
      const paginated = f.op === "dashboards.list";
      const matches = f.hits(answer.data, text);
      const hits = (
        paginated || f.op === "agents.list"
          ? matches.toSorted(
              (a, b) =>
                score(hitValue(f.op, b), text, hitWords(b)) - score(hitValue(f.op, a), text, hitWords(a)),
            )
          : matches
      ).slice(0, paginated ? undefined : 6);
      if (!hits.length) return [];
      const key = f.op + ":" + f.title;
      const rank = Math.max(...hits.map((h) => score(hitValue(key, h), text, hitWords(h))));
      return [{ key, title: f.title, icon: f.icon, hits, rank, paginated }];
    })
    // A later response can add a stronger label match than the first engine hit.
    .sort((a, b) => b.rank - a.rank);
  return { groups };
}

const hitValue = (group: string, h: Hit) => `hit ${group} ${h.id}`;
const hitWords = (h: Hit) => [h.title, h.sub ?? ""];

const Group = ({ title, children }: { title: string; children: ReactNode }) => (
  <K.Group
    heading={title}
    className="[&_[cmdk-group-heading]]:px-2.5 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:pt-2.5 [&_[cmdk-group-heading]]:text-xs [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:text-mute"
  >
    {children}
  </K.Group>
);
function Item({
  icon,
  sub,
  origin,
  shortcut,
  words,
  children,
  ...rest
}: {
  icon?: ReactNode;
  sub?: string | null;
  origin?: string;
  shortcut?: string;
  words?: string[];
  value: string;
  forceMount?: boolean;
  onSelect: () => void;
  children: ReactNode;
}) {
  return (
    <K.Item
      keywords={words}
      {...rest}
      className="flex select-none items-center gap-3 rounded-md px-2.5 py-2 data-[selected=true]:bg-hover"
    >
      <span className="flex w-4 shrink-0 justify-center text-mute">{icon}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate">
          {children}
          {sub && (
            <>
              {" "}
              <span className="ml-2 text-sm text-mute">{sub}</span>
            </>
          )}
        </span>
        {origin && (
          <bdi dir="auto" className="block truncate text-xs text-mute" title={origin}>
            {origin}
          </bdi>
        )}
      </span>
      {shortcut && <Keys combo={shortcut} className="touch:hidden" />}
    </K.Item>
  );
}

/** Find anything, go anywhere, do anything. Opens with Cmd K. `>` shows only things to do. */
import { useQueries } from "@tanstack/react-query";
import { Command as K } from "cmdk";
import { MessageSquare, Play } from "lucide-react";
import { Dialog as D } from "radix-ui";
import { type ReactNode, useDeferredValue, useEffect, useRef, useState } from "react";
import type { OperationInfo } from "@/contracts";
import { opQuery, useEngine, useHas, useOperations, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { cx } from "@/kit/cx";
import { Keys } from "@/kit/keys";
import { panelLook } from "@/kit/overlay";
import { useStore } from "@/kit/store";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { useCan, useMay } from "./role";
import { useAreas } from "./areas";
import { useCommands } from "./commands";
import { features } from "./features";
import { finders as extra } from "./finders";
import { ui } from "./layout";
import { OperationDialog } from "./operation";
import { go } from "./router";

export function SearchDialog() {
  const initial = useStore(ui, (v) => v.search);
  const [op, setOp] = useState<OperationInfo | null>(null);
  const close = () => ui.set((v) => ({ ...v, search: false }));
  return (
    <>
      <D.Root open={initial !== false} onOpenChange={(o) => !o && close()}>
        <D.Portal>
          <D.Overlay className="anim-fade fixed inset-0 z-40 bg-scrim" />
          <D.Content
            aria-describedby={undefined}
            onCloseAutoFocus={(e) => {
              if (document.querySelector('[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]'))
                e.preventDefault();
            }}
            className={cx(
              panelLook,
              "anim-sheet fixed left-1/2 top-[14vh] z-40 w-[min(40rem,calc(100vw-1.5rem))] -translate-x-1/2 overflow-hidden [--sheet-x:0] [--sheet-y:8px] narrow:top-3",
            )}
          >
            <D.Title className="sr-only">{t("Search")}</D.Title>
            <Palette start={(initial || "").trim()} close={close} onOperation={setOp} />
          </D.Content>
        </D.Portal>
      </D.Root>
      {op && <OperationDialog op={op} onClose={() => setOp(null)} />}
    </>
  );
}

function Palette({
  start,
  close,
  onOperation,
}: {
  start: string;
  close: () => void;
  onOperation: (o: OperationInfo) => void;
}) {
  const [text, setText] = useState(start);
  const doing = text.startsWith(">");
  const query = (doing ? text.slice(1) : text).trim();
  const areas = useAreas();
  const commands = useCommands();
  const { data: ops } = useOperations();
  const offer = useOfferDraft("new");
  const mayAsk = useMay("messages.send");
  const canAsk = useHas("messages.send") && mayAsk;
  const found = useHits(doing ? "" : query);
  // What Enter opens. The first line, also when results arrive late, until the arrows choose another.
  const [chosen, setChosen] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const moved = useRef(false);
  const shown = `${query}|${doing}|${found.groups.map((g) => g.hits.map((h) => h.id).join()).join("|")}|${ops?.size ?? 0}`;
  useEffect(() => {
    // New lines are scored and put in order after they mount, so look one frame later.
    const frame = requestAnimationFrame(() => {
      const first = list.current?.querySelector("[cmdk-item]")?.getAttribute("data-value");
      if (first && !moved.current) setChosen(first);
    });
    return () => cancelAnimationFrame(frame);
  }, [shown]);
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
      filter={score}
      value={chosen}
      onValueChange={setChosen}
      onKeyDown={(e) => {
        if (e.key.startsWith("Arrow")) moved.current = true;
      }}
    >
      <K.Input
        autoFocus
        value={text}
        onValueChange={(v) => {
          moved.current = false;
          setText(v);
        }}
        placeholder={t("Search, or type > to do something")}
        className="h-12 w-full border-b border-line bg-transparent px-4 text-read outline-none touch:text-[16px]"
      />
      <K.List ref={list} className="max-h-[min(26rem,60vh)] overflow-y-auto p-1.5">
        {/* Asking for it is the better answer when nothing matches. */}
        {!asks && (
          <K.Empty className="px-3 py-8 text-center text-fg2">
            {t("Nothing matches “{text}”", { text: query })}
          </K.Empty>
        )}
        {found.groups.map((g) => (
          <Group key={g.title} title={t(g.title)}>
            {g.hits.map((h) => (
              <Item
                key={h.id}
                value={`${query} ${h.title} ${h.id}`}
                icon={<g.icon size={16} strokeWidth={1.75} />}
                sub={h.sub}
                onSelect={pick(() => go(h.to))}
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
              .filter((c) => c.id !== "search" && c.id !== "do" && (!c.available || c.available()))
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
                    requestAnimationFrame(() => {
                      if (here?.isConnected && location.href === url && (!c.available || c.available()))
                        c.run({ go });
                    });
                  })}
                >
                  {t(c.title)}
                </Item>
              ))}
            {[...(ops?.values() ?? [])].map((o) => (
              <Item
                key={o.name}
                value={`op ${o.name}`}
                words={[o.title, o.name.replaceAll(/[._]/g, " ")]}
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
      <footer className="flex items-center gap-4 border-t border-line px-4 py-2 text-xs text-mute touch:hidden">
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

/** Every typed word must start a word of the item. Prefixes and shorter names come first. */
export function score(value: string, search: string, keywords: string[] = []): number {
  const words = search.toLowerCase().replace(/^>/, "").trim().split(/\s+/).filter(Boolean);
  if (!words.length) return value.startsWith("op ") ? 0.1 : 1;
  const hay = `${value.replace(/^(go|do|op) /, "")} ${keywords.join(" ")}`.toLowerCase();
  let total = 0;
  for (const w of words) {
    const at = hay.indexOf(w);
    if (at < 0) return 0;
    const starts = at === 0 || /[\s._-]/.test(hay[at - 1] ?? "");
    if (!starts && w.length < 3) return 0;
    total += at === 0 ? 1 : starts ? 0.8 : 0.3;
  }
  const base = total / words.length;
  return value.startsWith("op ") ? base * 0.5 : base;
}

function useHits(query: string) {
  const text = useDeferredValue(query);
  const can = useCan();
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const { data: ops } = useOperations();
  const finders =
    text.length < 2
      ? []
      : features
          .flatMap((f) => (f.find ?? []).map((x) => ({ ...x, icon: f.icon })))
          .concat(extra)
          .filter((f) => ops?.has(f.op) && can(f.op))
          .toSorted((a, b) => Number(a.last ?? false) - Number(b.last ?? false));
  const answers = useQueries({
    queries: finders.map((f) => opQuery(engine, workspace, f.op, f.input(text) as never)),
  });
  return {
    groups: finders
      .map((f, i) => {
        const data = answers[i]?.data;
        return {
          title: f.title,
          icon: f.icon,
          hits:
            text !== query || data === undefined || answers[i]?.isError ? [] : f.hits(data, text).slice(0, 6),
        };
      })
      .filter((g) => g.hits.length),
  };
}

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
  shortcut,
  words,
  children,
  ...rest
}: {
  icon?: ReactNode;
  sub?: string | null;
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
      <span className="min-w-0 flex-1 truncate">
        {children}
        {sub && <span className="ml-2 text-sm text-mute">{sub}</span>}
      </span>
      {shortcut && <Keys combo={shortcut} className="touch:hidden" />}
    </K.Item>
  );
}

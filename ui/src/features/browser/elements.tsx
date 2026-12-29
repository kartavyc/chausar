import { MousePointer2, RefreshCw, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { BrowserElement, BrowserElements, Tab } from "@/contracts";
import { asError, useCall, useEngine, useHasAll, useOp, useWorkspace } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { writableHere } from "@/features/chat/draft-writer";
import { useBrowserDraft, newChatArea } from "@/features/chat/new-draft";
import { draftStore, useDraftKey } from "@/features/chat/drafts";
import {
  canReadTabs,
  elementLimit,
  elementRole,
  previewElements,
  type PickedElement,
  reviewTabMention,
  tabRef,
} from "@/features/chat/tab-reference";
import { useTabRecipient } from "@/features/chat/use-tab-choice";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, IconButton, Select, Waiting, cx, useStore } from "@/kit";
import { closePanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { useTabProfiles } from "./profile-label";
import { ElementPreview } from "./element-preview";
import type { Frame } from "./stream";
import { tabSite } from "./words";

export function ElementButton({ tab, frame, compact }: { tab: Tab; frame: Frame | null; compact?: boolean }) {
  const owner = useOwner();
  const available = useHasAll([
    "browser.elements",
    "browser.tabs",
    "browser.profiles",
    "agents.get",
    "people.me",
    "conversations.get",
  ]);
  const { chat, draft } = useBrowserDraft();
  const [open, set] = useState(false);
  if (!owner || !available) return null;
  const locked = !tab.live || tab.state !== "agent" || !!tab.dialog || !tabSite(tab);
  const disabled = !frame || locked;
  const why = tab.state !== "agent" ? t("Hand the tab back before picking an element.") : undefined;
  return (
    <>
      {compact ? (
        <IconButton
          label={why ?? t("Pick element")}
          icon={MousePointer2}
          aria-disabled={disabled}
          disabled={disabled && !why}
          onClick={() => !disabled && set(true)}
        />
      ) : (
        <Button
          size="sm"
          icon={MousePointer2}
          why={why}
          disabled={disabled && !why}
          onClick={() => set(true)}
        >
          {t("Pick element")}
        </Button>
      )}
      {/* A navigation takes the picture away for a moment. The open notes stay. */}
      {open && !locked && (
        <Picker key={draft} tab={tab} frame={frame} chat={chat} draft={draft} close={() => set(false)} />
      )}
    </>
  );
}

function describe(el: BrowserElement) {
  return elementRole(el.role) + " · " + el.label + " [" + el.ref + "]";
}

// A still page needs one read. Coalesce changes on moving pages and keep at most one
// capture in flight. Close, route change and refresh all discard late responses.
function useElements(tab: Tab, frame: Frame | null) {
  const refreshFrame = useRef<() => void>(undefined);
  useEffect(() => {
    if (frame?.viewer) refreshFrame.current?.();
  }, [frame]);
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const call = useCall();
  const [revision, set] = useState(0);
  const [read, show] = useState<{ url: string; data?: BrowserElements; error?: string }>();
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let running = false,
      pending = false;
    function schedule() {
      if (running) pending = true;
      else if (!timer) timer = setTimeout(load, 850);
    }
    async function load() {
      timer = undefined;
      running = true;
      // A read that began on the previous page must not offer its elements on this one.
      const began = visit;
      try {
        const data = await call("browser.elements", { tab: tab.id }, signal);
        if (!signal.aborted && began === visit) show({ url: tab.url, data });
      } catch (e) {
        if (!signal.aborted && began === visit) show({ url: tab.url, error: said(asError(e).message) });
      } finally {
        running = false;
        if (pending && !signal.aborted) {
          pending = false;
          schedule();
        }
      }
    }
    refreshFrame.current = schedule;
    let visit = 0;
    const off = engine.onSignal(tab.id, (event) => {
      if (event.workspace_id !== workspace || event.channel !== tab.id || signal.aborted) return;
      if (event.kind === "navigated") {
        visit++;
        show(undefined);
      }
      if (event.kind === "frame" || event.kind === "navigated") schedule();
    });
    void load();
    return () => {
      refreshFrame.current = undefined;
      controller.abort();
      clearTimeout(timer);
      off();
    };
  }, [call, tab.id, tab.url, revision, engine, workspace]);
  return {
    ...(read?.url === tab.url ? read : undefined),
    refresh: () => {
      show(undefined);
      set((n) => n + 1);
    },
  };
}

type Mark = { item: BrowserElement; note: string; excerpt?: PickedElement["excerpt"]; share?: true };

// A draft holds the person's words, opaque references and which excerpts they reviewed.
// The excerpt itself stays here until the person sends and the engine confirms it is unchanged.
function Picker({
  tab,
  frame,
  draft: beside,
  chat,
  close,
}: {
  tab: Tab;
  frame: Frame | null;
  draft: string;
  chat?: string;
  close: () => void;
}) {
  const ws = useWorkspace();
  const spaces = useOp("workspaces.list", {});
  const { team, lead, query } = useAgents();
  const [to, chooseAgent] = useState<string>();
  const separate = useDraftKey(newChatArea(to ? [to] : [], lead?.id));
  const draft = chat ? beside : separate;
  const source = draftStore(draft);
  const current = useStore(source);
  const recipient = useTabRecipient(source);
  const profiles = useTabProfiles();
  const profile = profiles.get(tab.profile_id);
  const allowed =
    query.error || profiles.query.error
      ? []
      : team.filter((a) => canReadTabs(a, ws.id, true) && tabRef(a, profile, tab));
  // Beside chat its composer is authoritative. Elsewhere explicitly review the recipient
  // of the new message, even when only one agent has access to this profile.
  const agent = allowed.find((a) => a.id === (chat ? recipient : (to ?? current.tab?.agent ?? lead?.id)));
  const ref = agent && tabRef(agent, profile, tab);
  const call = useCall();
  const engine = useEngine();
  const { data, error: readError, refresh } = useElements(tab, frame);
  const [error, fail] = useState("");
  const [busy, wait] = useState(false);
  const [previewSignal, setPreviewSignal] = useState<AbortSignal>();
  const previewing = !!previewSignal && !previewSignal.aborted;
  const [marks, mark] = useState<Mark[]>([]);
  const [over, point] = useState("");
  const [active, select] = useState("");
  const [replacing, replace] = useState("");
  const editor = useRef<HTMLTextAreaElement>(null);
  const check = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    const scope = new AbortController();
    check.current = scope;
    const off = engine.onSignal(tab.id, (event) => {
      if (event.workspace_id !== ws.id || event.channel !== tab.id || event.kind !== "navigated") return;
      check.current?.abort();
      check.current = new AbortController();
      setPreviewSignal(undefined);
    });
    return () => {
      off();
      check.current?.abort();
      check.current = null;
    };
  }, [draft, agent?.id, tab.id, tab.url, frame?.document, engine, ws.id]);
  const selected = marks.find((m) => m.item.stamp === active);
  const hover = data?.items.find((item) => item.stamp === over);
  const conflict =
    !!current.skill ||
    !!current.tool ||
    (!!current.tab &&
      (current.tab.id !== tab.id || current.tab.agent !== agent?.id || !!current.tab.elements));
  const stale = !!data && marks.some((m) => !data.items.some((item) => item.stamp === m.item.stamp));
  function choose(item: BrowserElement) {
    if (busy) return;
    fail("");
    if (!marks.some((m) => m.item.stamp === item.stamp)) {
      if (replacing) {
        mark(marks.map((m) => (m.item.stamp === replacing ? { item, note: m.note } : m)));
      } else {
        if (marks.length >= elementLimit) return;
        mark([...marks, { item, note: "" }]);
      }
    }
    replace("");
    select(item.stamp);
    point("");
    requestAnimationFrame(() => editor.current?.focus());
  }
  function remove(item: BrowserElement) {
    fail("");
    replace("");
    const rest = marks.filter((m) => m.item.stamp !== item.stamp);
    mark(rest);
    if (active === item.stamp) select(rest.at(-1)?.item.stamp ?? "");
  }
  async function preview(item: BrowserElement) {
    const signal = check.current?.signal;
    if (!signal || previewing || !frame || stale) return;
    fail("");
    setPreviewSignal(signal);
    try {
      const fresh = await previewElements(call, tab.id, [item.ref], signal);
      if (signal.aborted) return;
      const picked = fresh.items.find((x) => x.ref === item.ref && x.stamp === item.stamp);
      if (!picked) {
        refresh();
        fail(t("The page changed. Check the marked items before continuing."));
      } else if (picked.excerpt) {
        mark((current) =>
          current.map((m) => (m.item.stamp === item.stamp ? { ...m, excerpt: picked.excerpt } : m)),
        );
      } else fail(t("There is no page text available to share for this element."));
    } catch {
      if (!signal.aborted) fail(t("There is no page text available to share for this element."));
    } finally {
      if (check.current) setPreviewSignal((pending) => (pending === signal ? undefined : pending));
    }
  }
  async function attach() {
    const signal = check.current?.signal;
    const id = chat && chat !== "new" ? chat : undefined;
    if (!signal || !ref || !marks.length || busy || stale || conflict || replacing) return;
    const tab = {
      ...ref,
      elements: marks.map(({ item, share }) => ({
        ref: item.ref,
        stamp: item.stamp,
        ...(share && { share }),
      })),
    };
    wait(true);
    fail("");
    try {
      await reviewTabMention(call, tab, ws.id, agent?.id, signal, id);
      if (signal.aborted) return;
      if ((id && !writableHere(draft)) || source.get() !== current) {
        fail(t("The draft changed. Review it before adding your notes."));
        return;
      }
      const notes = marks.map(({ note }, i) => {
        const words = note.trim();
        return words && marks.length > 1 ? t("Element {n}", { n: i + 1 }) + " · " + words : words;
      });
      source.set((d) => ({ ...d, tab, text: [d.text, ...notes].filter(Boolean).join("\n\n") }));
      close();
      if (chat) closePanel();
      else go("/chat/new?with=" + encodeURIComponent(tab.agent));
    } catch (e) {
      if (!signal.aborted) fail(asError(e).message);
    } finally {
      if (check.current) wait(false);
    }
  }
  return (
    <Dialog
      open
      title={t("Pick element")}
      width="lg"
      onOpenChange={(o) => !o && close()}
      about={t("Point at the live page or choose from the list. Picking never clicks the page.")}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={busy}
            disabled={
              !frame || !data || !ref || conflict || stale || !!replacing || !marks.length || previewing
            }
            onClick={() => void attach()}
          >
            {t("Add to draft")}
          </Button>
        </>
      }
    >
      <div className="grid min-w-0 gap-2 text-sm">
        <div className="flex min-w-0 items-center justify-between gap-2">
          <span className="min-w-0 truncate font-medium">
            <bdi>{tabSite(tab)}</bdi> · <bdi>{profiles.label(tab.profile_id)}</bdi> · {tab.id.slice(-6)}
          </span>
          <Button
            size="sm"
            icon={RefreshCw}
            disabled={busy}
            onClick={() => {
              fail("");
              refresh();
            }}
          >
            {t("Refresh elements")}
          </Button>
        </div>
        {!chat && allowed.length > 0 && !conflict && (
          <Select
            label={t("Agent for this note")}
            placeholder={t("Choose an agent")}
            className="w-full min-w-0"
            value={agent?.id}
            disabled={busy || !!current.tab}
            onChange={chooseAgent}
            options={allowed.map((a) => ({ value: a.id, label: agentName(a), hint: a.id.slice(-6) }))}
          />
        )}
        <div className="min-w-0 text-fg2 wrap-anywhere" role="status">
          {conflict ? (
            t("Remove the other request or tab in your draft first.")
          ) : !ref || !agent ? (
            t("Choose a direct chat with an agent who already has access to this tab.")
          ) : (
            <>
              <p className="font-medium text-fg">
                <bdi>{workspaceName(ws, spaces.data)}</bdi> · <bdi>{agentName(agent)}</bdi> ·{" "}
                {chat && chat !== "new" ? t("Current chat") : t("New chat")}
              </p>
              {current.text && (
                <p>{t("Your current draft will be kept. This selection will be added to it.")}</p>
              )}
              <p>{t("Everyone in this workspace can read what you share after you send.")}</p>
            </>
          )}
        </div>
        {(readError || error) && (
          <p className="text-fail" role="alert">
            {readError || error}
          </p>
        )}
        {(!data || !frame) && !readError && <Waiting />}
        {data && frame && (
          <div
            className="relative mx-auto w-full overflow-hidden rounded-md border border-line bg-inner"
            style={{ maxWidth: "min(100%, 60vh)" }}
            onPointerLeave={() => point("")}
          >
            <img
              className="block w-full select-none"
              src={`data:image/jpeg;base64,${frame.data}`}
              alt={t("Live page")}
              draggable={false}
            />
            {data.items.map((item) => {
              const [x, y, w, h] = item.rect;
              if (x == null || y == null || w == null || h == null) return null;
              const n = marks.findIndex((m) => m.item.stamp === item.stamp);
              return (
                <button
                  key={item.stamp}
                  type="button"
                  tabIndex={-1}
                  aria-label={describe(item)}
                  aria-pressed={n >= 0}
                  className={cx(
                    "absolute cursor-crosshair rounded-sm outline-1 outline-accent/50",
                    (over === item.stamp || active === item.stamp) &&
                      "bg-accent/20 outline-2 outline-accent ring-1 ring-surface",
                  )}
                  style={{
                    left: x * 100 + "%",
                    top: y * 100 + "%",
                    width: w * 100 + "%",
                    height: h * 100 + "%",
                  }}
                  onPointerEnter={() => point(item.stamp)}
                  onPointerLeave={() => point("")}
                  disabled={busy || (!replacing && marks.length >= elementLimit && n < 0)}
                  onClick={() => choose(item)}
                >
                  {n >= 0 && (
                    <span className="absolute top-0 right-0 grid size-5 place-items-center rounded-full bg-accent font-bold text-accent-ink ring-1 ring-surface">
                      {n + 1}
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        )}
        <div className={cx("grid min-w-0 items-start gap-2", selected && "sm:grid-cols-2")}>
          <div className="grid min-w-0 gap-2">
            {data && (
              <>
                {data.items.length ? (
                  <Select
                    label={t("Visible elements")}
                    placeholder={t("Choose an element")}
                    className="w-full min-w-0"
                    disabled={busy}
                    value={hover?.stamp ?? data.items.find((e) => e.stamp === active)?.stamp}
                    onChange={(value) => {
                      const item = data.items.find((x) => x.stamp === value);
                      if (item) choose(item);
                    }}
                    options={data.items.map((e) => ({
                      value: e.stamp,
                      label: describe(e),
                      disabled:
                        !replacing &&
                        marks.length >= elementLimit &&
                        !marks.some((m) => m.item.stamp === e.stamp),
                    }))}
                  />
                ) : (
                  <p role="status">
                    {t("Nothing to pick here. Private areas, forms and embedded pages are excluded.")}
                  </p>
                )}
                {data.truncated && <p>{t("Only part of the page is included.")}</p>}
                {stale && (
                  <div role="alert" className="flex flex-wrap items-center gap-2 text-wait-strong">
                    <p className="min-w-0 flex-1 basis-52">
                      {replacing
                        ? t("Pick a replacement on the page to keep this note.")
                        : t("The page changed. Check the marked items before continuing.")}
                    </p>
                    {selected && !data.items.some((e) => e.stamp === active) && (
                      <Button size="sm" disabled={busy} onClick={() => replace(replacing ? "" : active)}>
                        {replacing ? t("Cancel") : t("Choose a replacement")}
                      </Button>
                    )}
                  </div>
                )}
              </>
            )}
            {marks.length > 0 && (
              <div className="flex flex-wrap gap-1">
                {marks.map(({ item }, i) => (
                  <div
                    key={item.stamp}
                    className="flex max-w-full items-center rounded-md border border-line"
                  >
                    <button
                      type="button"
                      aria-pressed={item.stamp === active}
                      className={cx(
                        "min-w-0 truncate rounded-sm px-2 py-1",
                        item.stamp === active && "bg-hover font-medium",
                      )}
                      disabled={busy}
                      onClick={() => choose(item)}
                    >
                      {i + 1} · <bdi>{item.label}</bdi>{" "}
                      {data && !data.items.some((e) => e.stamp === item.stamp) && t("Changed")}
                    </button>
                    <IconButton
                      size="sm"
                      icon={X}
                      label={t("Remove element {n}", { n: i + 1 })}
                      disabled={busy}
                      onClick={() => remove(item)}
                    />
                  </div>
                ))}
              </div>
            )}
          </div>
          {selected && (
            <div className="grid min-w-0 gap-2">
              <label className="grid min-w-0 gap-1">
                {t("Note or question")}
                <textarea
                  ref={editor}
                  rows={2}
                  maxLength={2000}
                  disabled={busy}
                  className="min-w-0 rounded-md border border-field bg-surface p-2 text-base"
                  value={selected.note}
                  onChange={(e) =>
                    mark(marks.map((m) => (m === selected ? { ...m, note: e.target.value } : m)))
                  }
                />
              </label>
              {data && frame && !stale && !replacing && (
                <ElementPreview
                  role={selected.item.role}
                  excerpt={selected.excerpt}
                  share={!!selected.share}
                  busy={busy}
                  previewing={previewing}
                  preview={() => void preview(selected.item)}
                  toggle={(share) => mark(marks.map((m) => (m === selected ? { ...m, share } : m)))}
                />
              )}
            </div>
          )}
        </div>
      </div>
    </Dialog>
  );
}

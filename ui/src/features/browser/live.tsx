import { ArrowLeft, ArrowRight, Globe, Hand, RotateCw } from "lucide-react";
import { type KeyboardEvent, type MouseEvent, type WheelEvent, useRef, useState } from "react";
import type { Tab } from "@/contracts";
import { useAction, useOp, useStatus, useCurrentServer, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, Input, Load, StateLabel, type StateWords, Status, cx, toast } from "@/kit";
import { useForeground } from "./foreground";
import { LocationRequest } from "./location";
import { useLiveFrame } from "./stream";
import { tabSite } from "./words";
import { ProfileLabel, useTabProfiles } from "./profile-label";
import { EditProfile } from "./profiles";
import { useTeaching } from "./teach-live";
import type { Action } from "./lesson";
import { PictureButton } from "./picture";
import { ElementButton } from "./elements";
import { AskPage } from "./ask-page";
import { SiteReset } from "./site-reset";
import { ReaderButton } from "./reader";
import { AgentChanged, Held, SiteLine } from "./sites";

const words: StateWords = {
  agent: ["quiet", "Watching"],
  asked: ["needs", "Needs you"],
  person: ["quiet", "You have control"],
  closed: ["done", "Closed"],
};

/** A tab as it looks right now, with the controls to drive it yourself. */
export function LiveTab({ id, compact }: { id: string; compact?: boolean }) {
  const tab = useOp("browser.tab", { tab: id }, { topics: ["browser_tabs", "browser_profiles"] });
  const status = useStatus();
  const ws = useWorkspace();
  const server = useCurrentServer();
  return (
    <Load query={tab}>
      {(x) => (
        <Live
          key={JSON.stringify([server.id, ws.id, x.id, x.profile_id, x.state, status.state])}
          tab={x}
          compact={compact}
        />
      )}
    </Load>
  );
}

function Live({ tab, compact }: { tab: Tab; compact?: boolean }) {
  const { frame, failed, retry, pause } = useLiveFrame(tab);
  const profiles = useTabProfiles();
  const profile = profiles.get(tab.profile_id);
  const label = profiles.label(tab.profile_id);
  const [editingProfile, edit] = useState(false);
  const take = useAction("browser.take");
  const back = useAction("browser.hand_back", { onSuccess: () => toast(t("Handed back to the agent")) });
  const input = useAction("browser.input", { quiet: true });
  const navigate = useAction("browser.navigate");
  const goBack = useAction("browser.back");
  const goForward = useAction("browser.forward");
  const reload = useAction("browser.reload");
  const dialog = useAction("browser.dialog");
  const mine = tab.state === "person";
  const foreground = useForeground(tab.id, !compact && tab.state === "agent" ? frame?.document : undefined);
  const interactive = mine || foreground.available;
  const teaching = useTeaching(tab.url);
  const live = tab.state !== "closed";
  const img = useRef<HTMLImageElement>(null);
  /** Screen pixels to page pixels. */
  const at = (e: { clientX: number; clientY: number }) => {
    const r = img.current!.getBoundingClientRect();
    const w = frame?.width ?? r.width;
    const h = frame?.height ?? r.height;
    return {
      x: Math.round(((e.clientX - r.left) / r.width) * w),
      y: Math.round(((e.clientY - r.top) / r.height) * h),
    };
  };
  const send = (events: unknown[], kind?: Action) => {
    if (!mine) {
      const first = events[0] as { type?: string };
      foreground.send(events, first.type === "mousePressed" || first.type === "keyDown");
      return;
    }
    const packet = { tab: tab.id, document: frame?.document, events };
    if (kind && teaching.active) teaching.note(kind, input.mutateAsync(packet));
    else input.mutate(packet);
  };
  const mouse = (type: string, e: MouseEvent, clicks = 0) =>
    send(
      [
        {
          kind: "mouse",
          type,
          ...at(e),
          button: type === "mouseMoved" ? "none" : "left",
          clicks,
          buttons: e.buttons,
        },
      ],
      type === "mousePressed" ? "click" : undefined,
    );
  const key = (e: KeyboardEvent) => {
    if (!interactive || (!mine && e.key === "Tab")) return;
    e.preventDefault();
    const ev: Record<string, unknown> = {
      kind: "key",
      type: e.type === "keydown" ? "keyDown" : "keyUp",
      key: e.key,
      code: e.code,
      // The page needs the key code for Enter, Tab, Backspace and the arrows to do anything.
      vk: e.keyCode,
      modifiers: (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.metaKey ? 4 : 0) | (e.shiftKey ? 8 : 0),
    };
    if (e.type === "keydown" && !e.metaKey && !e.ctrlKey) {
      if (e.key.length === 1) ev.text = e.key;
      else if (e.key === "Enter") ev.text = "\r";
    }
    send([ev], e.type === "keydown" ? (e.key === "Enter" || e.key === "Tab" ? "key" : "input") : undefined);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {teaching.notice}
      <Bar
        tab={tab}
        compact={compact}
        go={(url) => navigate.mutate({ tab: tab.id, url })}
        back={() => goBack.mutate({ tab: tab.id })}
        forward={() => goForward.mutate({ tab: tab.id })}
        reload={() => reload.mutate({ tab: tab.id })}
        canDrive={mine}
      />
      <div className="flex flex-wrap items-center gap-2 border-b border-line px-3 py-2">
        <button
          type="button"
          className="inline-flex min-h-7 min-w-0 max-w-48 items-center rounded-md border border-line px-2 text-sm font-medium enabled:hover:bg-hover narrow:max-w-[55%]"
          aria-label={profile ? t("Manage browser profile {name}", { name: label }) : label}
          aria-haspopup="dialog"
          disabled={!profile}
          onClick={() => edit(true)}
        >
          <ProfileLabel id={tab.profile_id} label={label} shared={profiles.shared === tab.profile_id} />
        </button>
        {editingProfile && profile && <EditProfile profile={profile} close={() => edit(false)} />}
        {live && profile && !profiles.query.error && <SiteReset tab={tab} profile={profile} label={label} />}
        {foreground.active ? (
          <Button size="sm" onClick={foreground.release}>
            {t("Agent paused · Resume")}
          </Button>
        ) : (
          <StateLabel state={tab.state} words={words} />
        )}
        {tab.reason && tab.state !== "person" && (
          <span className="min-w-0 truncate text-sm text-fg2">{tab.reason}</span>
        )}
        <span className="flex-1" />
        {live && mine && teaching.controls}
        {live && <ReaderButton tab={tab.id} compact={compact} pause={pause} />}
        {live && <PictureButton tab={tab} ready={!!frame} />}
        {live && <ElementButton tab={tab} frame={frame} compact={compact} />}
        {live && <AskPage image={img} ready={!!frame} compact={compact} />}
        {live &&
          (mine ? (
            <Button
              kind="primary"
              icon={Hand}
              disabled={teaching.active}
              busy={back.isPending}
              onClick={() => back.mutate({ tab: tab.id })}
            >
              {t("Hand back")}
            </Button>
          ) : (
            <Button
              kind={tab.state === "asked" ? "primary" : "plain"}
              icon={Hand}
              busy={take.isPending}
              onClick={() => take.mutate({ tab: tab.id })}
            >
              {t("Take over")}
            </Button>
          ))}
      </div>
      {live && frame && <LocationRequest tab={tab} />}
      {live && <SiteLine tab={tab} />}
      {live && <AgentChanged tab={tab.id} />}
      {live && <Held profile={tab.profile_id} site={tab.site} />}
      {tab.dialog && (
        <div className="flex flex-wrap items-center gap-2 border-b border-line bg-inner px-3 py-2 text-sm">
          <span className="min-w-0 flex-1">
            {t("The page asks: {message}", { message: tab.dialog.message })}
          </span>
          <Button size="sm" onClick={() => dialog.mutate({ tab: tab.id, accept: true })}>
            {t("OK")}
          </Button>
          <Button size="sm" kind="ghost" onClick={() => dialog.mutate({ tab: tab.id, accept: false })}>
            {t("Cancel")}
          </Button>
        </div>
      )}
      <div className="relative min-h-0 flex-1 overflow-auto bg-inner">
        {frame ? (
          <div className="relative">
            <img
              key={frame.document}
              ref={img}
              src={`data:image/jpeg;base64,${frame.data}`}
              alt={t("Live view of {title}", {
                title: compact ? tabSite(tab) || t("Browser") : tab.title || tab.url,
              })}
              draggable={false}
              tabIndex={interactive ? 0 : -1}
              className={cx(
                "block w-full select-none",
                interactive
                  ? "cursor-default outline-none focus-visible:ring-2 focus-visible:ring-focus"
                  : "cursor-not-allowed",
              )}
              onMouseDown={(e) => {
                e.currentTarget.focus();
                mouse("mousePressed", e, e.detail);
              }}
              onMouseUp={(e) => mouse("mouseReleased", e, e.detail)}
              onMouseMove={(e) => {
                if (interactive && e.buttons) mouse("mouseMoved", e);
              }}
              onWheel={(e: WheelEvent) =>
                send([{ kind: "wheel", ...at(e), dx: e.deltaX, dy: e.deltaY }], "scroll")
              }
              onKeyDown={key}
              onKeyUp={key}
              onPaste={(e) => send([{ kind: "text", text: e.clipboardData.getData("text") }], "input")}
            />
          </div>
        ) : (
          <div className="flex h-full min-h-48 items-center justify-center">
            {failed && live ? (
              <div className="flex flex-col items-center gap-3 p-4 text-center">
                <Status tone="trouble">{t("The live view didn’t start.")}</Status>
                <Button size="sm" onClick={retry}>
                  {t("Try again")}
                </Button>
              </div>
            ) : (
              <Status tone="quiet">{live ? t("Waiting for the page") : t("This tab is closed")}</Status>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

function Bar({
  tab,
  compact,
  go,
  back,
  forward,
  reload,
  canDrive,
}: {
  tab: Tab;
  compact?: boolean;
  go: (url: string) => void;
  back: () => void;
  forward: () => void;
  reload: () => void;
  canDrive: boolean;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const why = canDrive ? null : t("Take over to drive the page yourself");
  return (
    <form
      className="flex items-center gap-1 border-b border-line px-2 py-1.5"
      onSubmit={(e) => {
        e.preventDefault();
        if (typed?.trim()) go(typed.trim());
        setTyped(null);
      }}
    >
      {(!compact || canDrive) && (
        <>
          <IconButton
            icon={ArrowLeft}
            label={t("Back")}
            size="sm"
            kind="ghost"
            disabled={!canDrive}
            onClick={back}
          />
          <IconButton
            icon={ArrowRight}
            label={t("Forward")}
            size="sm"
            kind="ghost"
            disabled={!canDrive}
            onClick={forward}
          />
        </>
      )}
      <IconButton
        icon={RotateCw}
        label={t("Reload")}
        size="sm"
        kind="ghost"
        disabled={!canDrive}
        onClick={reload}
      />
      <div className="relative min-w-0 flex-1">
        <Globe
          size={14}
          aria-hidden
          className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-mute"
        />
        <Input
          aria-label={t("Address")}
          title={why ?? undefined}
          readOnly={!canDrive}
          value={typed ?? (compact && !canDrive ? tabSite(tab) : tab.url)}
          onFocus={(e) => e.currentTarget.select()}
          onChange={(e) => setTyped(e.target.value)}
          onBlur={() => setTyped(null)}
          className="pl-8 font-mono text-sm"
        />
      </div>
    </form>
  );
}

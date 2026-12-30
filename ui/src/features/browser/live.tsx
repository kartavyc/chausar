import { ArrowLeft, ArrowRight, Globe, Hand, RotateCw } from "lucide-react";
import { useRef, useState } from "react";
import type { CheckoutReview, Tab } from "@/contracts";
import { useAction, useOp, useStatus, useCurrentServer, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, Input, Load, money, StateLabel, type StateWords, Status, toast } from "@/kit";
import { useForeground } from "./foreground";
import { useDirectInput } from "./input";
import { LocationRequest } from "./location";
import { privateEntry, useLiveFrame } from "./stream";
import { Surface } from "./surface";
import { tabSite } from "./words";
import { ProfileLabel, useTabProfiles } from "./profile-label";
import { EditProfile } from "./profiles";
import { useTeaching } from "./teach-live";
import type { RecordingLesson } from "./lesson-recording";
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
type LessonReview = (lesson: RecordingLesson) => void;
export function LiveTab({ id, compact, inChat }: { id: string; compact?: boolean; inChat?: LessonReview }) {
  const tab = useOp("browser.tab", { tab: id }, { topics: ["browser_tabs", "browser_profiles"] });
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const status = useStatus();
  // The view can unmount while identity is being checked again. Keep the
  // decision here so reconnecting cannot reset it by mounting a new stream.
  const [consent, allow] = useState(status);
  const ws = useWorkspace();
  const server = useCurrentServer();
  return (
    <Load query={tab}>
      {(x) =>
        inChat &&
        (x.id !== id ||
          !x.live ||
          x.state === "closed" ||
          privateEntry(x) ||
          x.checkout ||
          me.error ||
          !me.data?.host_owner) ? (
          <p role="status" className="p-4 text-sm">
            {t("This tab is unavailable for teaching. Choose a regular tab on the host computer.")}
          </p>
        ) : privateEntry(x) && (me.error || !me.data?.host_owner) ? (
          <div role="status" className="p-4 text-sm">
            {t("Continue on the computer hosting Chausar. This page is private.")}
          </div>
        ) : (
          <Live
            key={JSON.stringify([
              server.id,
              ws.id,
              x.id,
              x.profile_id,
              x.state,
              privateEntry(x),
              status.state,
            ])}
            tab={x}
            inChat={inChat}
            mayShowPrivate={consent === status}
            reveal={() => allow(status)}
            hostOwner={!!me.data?.host_owner && !me.error}
            compact={compact}
          />
        )
      }
    </Load>
  );
}

function Live({
  tab,
  inChat,
  compact,
  hostOwner,
  mayShowPrivate,
  reveal,
}: {
  tab: Tab;
  inChat?: LessonReview;
  compact?: boolean;
  hostOwner: boolean;
  mayShowPrivate: boolean;
  reveal: () => void;
}) {
  const { frame, failed, retry, pause, wake, reconnect, disconnected, stopped } = useLiveFrame(
    tab,
    mayShowPrivate,
  );
  const personal = privateEntry(tab);
  const profiles = useTabProfiles();
  const profile = profiles.get(tab.profile_id);
  const label = profiles.label(tab.profile_id);
  const [editingProfile, edit] = useState(false);
  const take = useAction("browser.take");
  const request = useAction("browser.ask_person");
  const close = useAction("browser.close");
  const back = useAction("browser.hand_back", { onSuccess: () => toast(t("Handed back to the agent")) });
  const navigate = useAction("browser.navigate");
  const goBack = useAction("browser.back");
  const goForward = useAction("browser.forward");
  const reload = useAction("browser.reload");
  const dialog = useAction("browser.dialog");
  const mine = tab.state === "person";
  const checkout = tab.checkout;
  const foreground = useForeground(
    tab.id,
    !compact && tab.state === "agent" ? frame?.document : undefined,
    frame?.viewer,
  );
  const input = useDirectInput(tab.id, frame, mine, wake);
  const interactive = mine || foreground.available;
  const teaching = useTeaching(tab.url, inChat);
  const live = tab.state !== "closed";
  const img = useRef<HTMLImageElement>(null);
  const changeControl = (action: () => Promise<unknown>) => {
    // Discard the picture and unsent input on the press, even on a slow link.
    pause(true);
    void action().catch(() => pause(false));
  };
  const send = (events: unknown[], kind?: Action) => {
    if (!mine) {
      foreground.send(events, kind !== undefined);
      return;
    }
    const sent = input(events);
    if (!sent) return;
    if (!personal && kind && teaching.active) teaching.note(kind, sent);
    else void sent.catch(() => {});
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {!personal && teaching.notice}
      {!personal && (
        <Bar
          tab={tab}
          compact={compact}
          go={(url) => navigate.mutate({ tab: tab.id, url })}
          back={() => goBack.mutate({ tab: tab.id })}
          forward={() => goForward.mutate({ tab: tab.id })}
          reload={() => reload.mutate({ tab: tab.id })}
          canDrive={mine}
        />
      )}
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
        {live && !personal && profile && !profiles.query.error && (
          <SiteReset tab={tab} profile={profile} label={label} />
        )}
        {foreground.active ? (
          <Button size="sm" onClick={foreground.release}>
            {t("Agent paused · Resume")}
          </Button>
        ) : (
          <StateLabel state={tab.state} words={words} />
        )}
        {tab.reason && tab.state !== "person" && !checkout && (
          <span className="min-w-0 truncate text-sm text-fg2">{tab.reason}</span>
        )}
        <span className="flex-1" />
        {live && !personal && (
          <>
            {mine && teaching.controls}
            {!inChat && (
              <>
                <ReaderButton tab={tab.id} compact={compact} pause={pause} />
                <PictureButton tab={tab} ready={!!frame} />
                <ElementButton tab={tab} frame={frame} compact={compact} />
                <AskPage image={img} ready={!!frame} compact={compact} />
              </>
            )}
          </>
        )}
        {tab.state === "agent" && hostOwner && !inChat && !foreground.active && (
          <Button
            size="sm"
            busy={request.isPending}
            onClick={() =>
              changeControl(() => request.mutateAsync({ tab: tab.id, reason: t("Private entry") }))
            }
          >
            {t("Start private entry")}
          </Button>
        )}
        {live &&
          !stopped &&
          !disconnected &&
          !reconnect &&
          (mine ? (
            <Button
              kind="primary"
              icon={Hand}
              disabled={!personal && teaching.active}
              busy={back.isPending}
              onClick={() =>
                changeControl(() =>
                  back.mutateAsync({ tab: tab.id, ...(checkout && { clear_checkout: true }) }),
                )
              }
            >
              {personal ? t("Clear page and hand back") : t("Hand back")}
            </Button>
          ) : (
            <Button
              kind={tab.state === "asked" ? "primary" : "plain"}
              icon={Hand}
              busy={take.isPending}
              onClick={() => changeControl(() => take.mutateAsync({ tab: tab.id }))}
            >
              {t("Take over")}
            </Button>
          ))}
      </div>
      {live && personal && (
        <section className="space-y-1 border-b border-line bg-inner px-3 py-2 text-sm">
          <p className="font-medium">{t("Private entry")}</p>
          {frame?.origin && (
            <bdi className="block break-all font-mono" dir="ltr">
              {frame.origin}
            </bdi>
          )}
          <p>
            {t(
              "Only the owner on this computer can see the live page. Page inspection, recording and shared pictures are paused.",
            )}
          </p>
          {!checkout && <p>{t("Handing back closes this page and returns a blank tab to the agent.")}</p>}
          {mine && !checkout && <AgentChanged tab={tab.id} />}
        </section>
      )}
      {live && checkout && <CheckoutNotice review={checkout} mine={mine} />}
      {live && !personal && (
        <>
          {frame?.document && <LocationRequest tab={tab} documentId={frame.document} />}
          <SiteLine tab={tab} />
          <AgentChanged tab={tab.id} />
          <Held profile={tab.profile_id} site={tab.site} />
        </>
      )}
      {!personal && tab.dialog && (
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
        <Surface
          frame={frame}
          image={img}
          title={
            checkout
              ? t("Checkout verification")
              : t("Live view of {title}", {
                  title: personal
                    ? t("Private entry")
                    : compact
                      ? tabSite(tab) || t("Browser")
                      : tab.title || tab.url,
                })
          }
          mine={mine}
          interactive={interactive}
          driving={!failed && (mine || (!compact && tab.state === "agent"))}
          send={send}
        >
          <div className="flex h-full min-h-48 items-center justify-center">
            {live && personal && stopped ? (
              <div className="flex max-w-md flex-col items-center gap-3 p-4 text-center">
                <Status tone="trouble">{t("The private browser session ended.")}</Status>
                <p className="text-sm">
                  {checkout
                    ? t("Check whether the payment went through before starting again.")
                    : t("Close this tab and start a new private session when you’re ready.")}
                </p>
                <Button size="sm" busy={close.isPending} onClick={() => close.mutate({ tab: tab.id })}>
                  {t("Close tab")}
                </Button>
              </div>
            ) : live && disconnected ? (
              <Status tone="quiet">{t("Connection lost. Your private page is hidden.")}</Status>
            ) : live && reconnect ? (
              <div className="flex flex-col items-center gap-3 p-4 text-center">
                <Status tone="quiet">{t("Reconnected. Your private page is hidden.")}</Status>
                <Button size="sm" onClick={reveal}>
                  {t("Show private page")}
                </Button>
              </div>
            ) : failed && live ? (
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
        </Surface>
      </div>
    </div>
  );
}

function CheckoutNotice({ review, mine }: { review: CheckoutReview; mine: boolean }) {
  return (
    <section className="space-y-1 border-b border-line bg-inner px-3 py-2 text-sm" aria-live="polite">
      <p className="font-medium">{t("Checkout verification")}</p>
      {review.merchant && <p>{t("Reviewed merchant {name}", { name: review.merchant })}</p>}
      {review.site && <p>{t("Reviewed checkout site {site}", { site: review.site })}</p>}
      {review.total && <p>{t("Reviewed total {amount}", { amount: money(review.total) })}</p>}
      <p>
        {review.changed
          ? t(
              "The checkout details changed. The earlier approval expired. Check the new details before continuing.",
            )
          : t("Check the merchant and amount on the page before you verify.")}
      </p>
      <p className="text-fg2">
        {mine
          ? t(
              "Enter verification details only on the page. Handing back closes this page and opens a blank tab.",
            )
          : t("Take over to complete verification yourself.")}
      </p>
    </section>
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

import { CalendarDays, Check, Clock3, Inbox, Mail, RotateCcw } from "lucide-react";
import { useState } from "react";
import { useHas, useWorkspace } from "@/engine";
import { works } from "@/features/ai/ask";
import { useProviders } from "@/features/ai/use-providers";
import { useMayConnectAI } from "@/features/ai/where";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { t } from "@/i18n";
import { Button, Dialog, Segmented } from "@/kit";
import { useMay } from "@/shell/role";
import { go, useQueryValue } from "@/shell/router";

import { requests, useSampleSchedule, type Slot } from "./sample-schedule";
export function Example({ onChoose }: { onChoose?: () => void }) {
  const [open, setOpen] = useState(false);
  const [, setup] = useQueryValue("setup");
  return (
    <>
      <Button size="sm" kind="ghost" icon={CalendarDays} onClick={() => setOpen(true)}>
        {t("Try an example")}
      </Button>
      {open && <Schedule choose={onChoose ?? (() => setup("ai"))} close={() => setOpen(false)} />}
    </>
  );
}

function Schedule({ choose, close }: { choose: () => void; close: () => void }) {
  const { view, show, slot, setSlot, priority, setPriority, accepted, inside, reset } = useSampleSchedule();
  const offer = useOfferDraft("new");
  const review = useOfferDraft("home");
  const workspace = useWorkspace();
  const ready = useProviders().list.some(works);
  const mayWrite = useMay("messages.send");
  const canWrite = useHas("messages.send") && mayWrite;
  const mayConnect = useMayConnectAI();
  const draft = ready && canWrite;
  const words = t(
    "Ask me about my job search and when I’m free. Help me check interview invitations for clashes. Prepare replies for my review. Don’t send or book anything.",
  );
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={close}
      title={t("Which interviews fit?")}
      about={t("Four sample requests for Tuesday, 45 minutes each. This example uses no AI or account data.")}
      actions={
        <>
          <Button kind="ghost" icon={RotateCcw} onClick={reset}>
            {t("Reset example")}
          </Button>
          {draft ? (
            <Button
              kind="primary"
              onClick={() => {
                offer(words);
                close();
                go("/chat/new");
              }}
            >
              {t("Open as draft")}
            </Button>
          ) : mayConnect && !ready ? (
            <Button
              kind="primary"
              onClick={() => {
                // Leave the existing Home draft and its attachments untouched.
                if (canWrite) review(words, { review: true });
                close();
                choose();
              }}
            >
              {t("Choose an AI")}
            </Button>
          ) : (
            <Button onClick={close}>{t("Close")}</Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        <Segmented
          label={t("Example workspace")}
          className="w-full"
          value={view}
          onChange={show}
          options={[
            { value: "inbox", label: t("Invites"), icon: <Inbox size={15} aria-hidden /> },
            { value: "schedule", label: t("Schedule"), icon: <CalendarDays size={15} aria-hidden /> },
            { value: "replies", label: t("Replies"), icon: <Mail size={15} aria-hidden /> },
          ]}
        />
        {view === "schedule" && (
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="font-medium">{t("When are you free?")}</span>
            <Segmented<Slot>
              label={t("When are you free?")}
              value={slot}
              onChange={setSlot}
              options={[
                { value: "morning", label: t("Morning") },
                { value: "afternoon", label: t("Afternoon") },
                { value: "evening", label: t("Evening") },
              ]}
            />
          </div>
        )}
        <div className="overflow-hidden rounded-xl border border-line">
          <p role="status" className="bg-inner px-3 py-2 font-medium">
            {view === "inbox"
              ? t("Tuesday’s invitations")
              : t("Can confirm {fit} · Reschedule {move}", {
                  fit: accepted.length,
                  move: requests.length - accepted.length,
                })}
          </p>
          <ul className="divide-y divide-line">
            {requests.map((r) => {
              const keep = accepted.includes(r);
              const clash = !keep && inside(r);
              return (
                <li key={r.name} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2.5">
                  {view === "inbox" ? (
                    <>
                      <span className="font-medium">{r.name}</span>
                      <p className="text-sm text-fg2">
                        {t("Can you meet on Tuesday at {time} for 45 minutes?", { time: r.at })}
                      </p>
                    </>
                  ) : view === "replies" ? (
                    <div>
                      <p className="font-medium">{t("Draft for {name}", { name: r.name })}</p>
                      <p className="text-sm text-fg2">
                        {keep
                          ? t("Thank you. Tuesday at {time} works for me.", { time: r.at })
                          : t("I can’t make Tuesday at {time}. Could we find another time?", { time: r.at })}
                      </p>
                    </div>
                  ) : (
                    <>
                      <span className="font-medium tabular-nums">{r.at}</span>
                      <div className="flex min-w-0 flex-1 basis-28 flex-wrap items-center gap-x-3">
                        <p className="w-16 font-medium">{r.name}</p>
                        <p className="flex items-center gap-1 text-sm text-fg2 [&>svg]:shrink-0">
                          {keep ? <Check size={14} aria-hidden /> : <Clock3 size={14} aria-hidden />}
                          {keep
                            ? t("Fits your schedule")
                            : clash
                              ? t("Overlaps with {name}", { name: priority.name })
                              : t("Outside your hours")}
                        </p>
                      </div>
                      {clash && (
                        <Button size="sm" onClick={() => setPriority(r)}>
                          {t("Keep {name} instead", { name: r.name })}
                        </Button>
                      )}
                    </>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
        <p className="text-fg2">
          {view === "inbox"
            ? t("Open Schedule to check these times against your hours.")
            : view === "replies"
              ? t("These sample replies stay here. Nothing is sent or booked.")
              : accepted.length
                ? t(
                    "Draft confirmations for the times that fit. Ask everyone else for another time. Review all replies before sending.",
                  )
                : t("No times fit. Try another part of the day or ask all four for new times.")}
        </p>
        {draft ? (
          <div className="rounded-xl bg-accent-soft p-3">
            <h3 className="mb-1 font-medium wrap-anywhere">
              {t("Your unsent draft in {name}", { name: workspace.name })}
            </h3>
            <p>{words}</p>
          </div>
        ) : !ready && mayConnect && canWrite ? (
          <p className="text-sm text-mute">
            {t("After connecting, review a request for your own schedule on Home.")}
          </p>
        ) : null}
      </div>
    </Dialog>
  );
}

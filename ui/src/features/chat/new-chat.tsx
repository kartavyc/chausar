import { ChevronDown } from "lucide-react";
import { desktopChat } from "./history-layout";
import { DraftOffer, useOfferDraft } from "./draft-offer";
import { useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, ErrorNote, Menu, Waiting, cx, useStore } from "@/kit";
import { FirstTask } from "@/features/agents/first-task";
import { useQueryValue } from "@/shell/router";
import { newChatArea, useNewChat, type NewChatArea } from "./new-draft";
import { draftStore, hasContents, useDraftKey } from "./drafts";
import { Face } from "@/features/agents/use-agents";
import { Starting } from "./starting";
import { Composer, type ComposerHandle } from "./composer";
import { useDrop } from "./conversation";
import { useDesktopDrop } from "./desktop-drop";
import { useStartChat } from "./send";
import { agentName } from "@/features/agents/names";
import { LookOnly } from "@/shell/look-only";
import { useAgentAccess, useMay } from "@/shell/role";
import { TeamButton } from "./team";
import { ImportChat } from "./history-import";
import { Audience } from "./audience";

/** A fresh page: who it is for, and where to write. */
export function NewChat() {
  const [asked] = useQueryValue("with");
  return <ComposeTo key={asked ?? ""} />;
}

function ComposeTo() {
  const desktop = desktopChat();
  const trayScreen = !!window.__CHAUSAR_TRAY_SCREEN__;
  const { team, lead, query, picked, setPicked, area } = useNewChat();
  const [text, setText] = useQueryValue("text");
  const key = useDraftKey(area);
  // A file alone can still start a review. The draft offer asks before adding words or opening a picker.
  const showStarters = useStore(draftStore(key), (draft) => !hasContents({ ...draft, files: [] }));
  const setDraft = useOfferDraft(area);
  const mayCreate = useMay("conversations.create");
  const maySend = useMay("messages.send");
  const access = useAgentAccess();
  const canStart = mayCreate && maySend;
  const recipients = canStart ? team.filter((a) => access([a.id], "chat")) : [];
  const chosen = picked.length
    ? picked.flatMap((id) => team.find((a) => a.id === id) ?? [])
    : lead
      ? [lead]
      : [];
  const writes =
    canStart &&
    access(
      chosen.map((a) => a.id),
      "chat",
    );
  // Older links can suggest words but never displace an existing draft or pick up its files.
  useEffect(() => {
    if (!text || !writes || !query.data) return;
    setDraft(text, { review: true });
    setText(null);
  }, [text, setText, setDraft, writes, query.data]);
  const start = useStartChat();
  const toggle = (id: string) => {
    const now = new Set(chosen.filter((a) => recipients.includes(a)).map((a) => a.id));
    if (now.has(id)) now.delete(id);
    else now.add(id);
    // Choosing a teammate means instead of the lead, unless the lead was chosen on purpose.
    if (!picked.length && lead && id !== lead.id) now.delete(lead.id);
    setPicked([...now]);
  };
  const only = chosen.length === 1 ? chosen[0] : undefined;
  const showChips = recipients.length > 1 || (recipients.length === 1 && !chosen.includes(recipients[0]!));
  // Files dropped here, from the browser or on the desktop window, go with the first message.
  const box = useRef<ComposerHandle>(null);
  const drop = useDrop((files) => box.current?.add(files));
  const zone = useDesktopDrop(box);
  // Empty recipients default to the lead on the server. Never substitute that person or silently
  // remove a participant if a chosen agent disappeared while the person was drafting.
  if (!query.data)
    return query.error ? <ErrorNote error={query.error} onRetry={() => void query.refetch()} /> : <Waiting />;
  if (picked.length && chosen.length !== picked.length)
    return canStart ? <ReviewRecipients key={key} draftKey={key} /> : <LookOnly />;
  return (
    <div
      data-drop-zone={writes ? zone : undefined}
      {...(writes ? drop.on : {})}
      className="flex h-full flex-col overflow-y-auto px-6 pb-[12vh] narrow:px-3 narrow:pb-3"
    >
      <div className="mx-auto my-auto w-full max-w-[42rem] py-5 [&_textarea]:min-h-20">
        <h2 className="mb-5 text-[2rem] leading-tight tracking-tight font-semibold text-balance wrap-anywhere narrow:px-1 narrow:text-2xl">
          {trayScreen
            ? t("Ask about screen")
            : only && !only.lead
              ? t("What should {name} work on?", { name: agentName(only) })
              : t("What should we work on?")}
        </h2>
        <div className="flex flex-wrap items-center justify-between gap-1">
          <Audience />
          {desktop && showChips && (
            <Menu
              label={t("Choose who answers")}
              trigger={
                <Button
                  kind="ghost"
                  size="sm"
                  icon={ChevronDown}
                  className="h-auto! min-h-8 max-w-full whitespace-normal! text-start"
                  aria-label={[t("Choose who answers"), ...chosen.map((agent) => agentName(agent))].join(
                    " · ",
                  )}
                >
                  <span className="min-w-0 wrap-anywhere">
                    {chosen.map((agent) => agentName(agent)).join(", ") || t("Choose who answers")}
                  </span>
                </Button>
              }
              items={recipients.map((a) => ({
                label: agentName(a),
                checked: chosen.includes(a),
                disabled: !chosen.includes(a) && chosen.length >= 12,
                onSelect: () => toggle(a.id),
              }))}
            />
          )}
          {!desktop && writes && <ImportChat agents={chosen} />}
        </div>
        {writes && !trayScreen && (
          <DraftOffer
            area={area}
            after={(file) => {
              box.current?.focus();
              if (file) box.current?.pick();
            }}
          />
        )}
        {!writes ? (
          <LookOnly />
        ) : (
          <Composer
            ref={box}
            draftKey={area}
            recipients={chosen}
            placeholder={
              only
                ? t("Message {name}", { name: agentName(only) })
                : chosen[0]
                  ? t("Message {name} or @mention another agent", { name: agentName(chosen[0]) })
                  : t("Message everyone here")
            }
            team={recipients}
            autoFocus
            onSend={(d) =>
              start(
                d,
                chosen.map((a) => a.id),
              )
            }
          />
        )}
        {writes &&
          !trayScreen &&
          showStarters &&
          (only && !only.lead ? (
            <FirstTask
              agent={only}
              write={(words) => {
                setDraft(words);
                box.current?.focus();
              }}
            />
          ) : (
            <Starting
              preview={!!only?.lead}
              write={(words, file) => {
                if (!setDraft(words, { file })) return;
                box.current?.focus();
                if (file) box.current?.pick();
              }}
            />
          ))}
        {desktop && recipients.length > 0 && (
          <details className="mt-3 text-sm text-fg2">
            <summary className="w-fit cursor-pointer rounded-md px-2 py-1.5 hover:bg-hover">
              {t("Other ways to start")}
            </summary>
            <div className="mt-1 flex flex-wrap items-center gap-1.5">
              <TeamButton />
              {writes && <ImportChat agents={chosen} />}
            </div>
          </details>
        )}
        {!desktop && recipients.length > 0 && (
          <div role="group" aria-label={t("Who it is for")} className="mt-4 flex flex-wrap gap-1.5">
            <TeamButton />
            {showChips &&
              recipients.map((a) => {
                const on = chosen.includes(a);
                return (
                  <button
                    key={a.id}
                    type="button"
                    aria-pressed={on}
                    disabled={!on && chosen.length >= 12}
                    onClick={() => toggle(a.id)}
                    className={cx(
                      "flex h-9 items-center gap-2 rounded-md border pl-1.5 pr-3 touch:h-11",
                      on ? "border-fg bg-surface font-medium" : "border-transparent text-fg2 hover:bg-hover",
                    )}
                  >
                    <Face agent={a} size={24} />
                    {agentName(a)}
                  </button>
                );
              })}
          </div>
        )}
      </div>
    </div>
  );
}

// A missing recipient must never change the destination of a draft. Keep the
// original intact and offer only the displayed words for a separate review.
function ReviewRecipients({ draftKey }: { draftKey: string }) {
  const { team, lead, setPicked } = useNewChat();
  const access = useAgentAccess();
  const [review, setReview] = useState(false);
  const { text, files } = useStore(draftStore(draftKey));
  return (
    <div className="m-auto w-full max-w-md space-y-3 overflow-y-auto p-5">
      <p role="status">{t("An agent you chose is no longer available. Your draft has not been sent.")}</p>
      {!review ? (
        <Button onClick={() => setReview(true)}>{t("Review recipients")}</Button>
      ) : (
        <>
          {text && (
            <textarea
              className="w-full rounded-lg border border-line bg-surface p-3"
              rows={4}
              readOnly
              aria-label={t("Original draft")}
              value={text}
            />
          )}
          {files.length > 0 && (
            <ul className="text-sm wrap-anywhere">
              {files.map((file) => (
                <li key={file.key}>{file.name}</li>
              ))}
            </ul>
          )}
          <p className="text-sm text-fg2">
            {t("Review the text in another draft. Files and tools stay here. Nothing is sent.")}
          </p>
          <div className="flex flex-wrap gap-2">
            {team
              .filter((agent) => agent.state === "active" && access([agent.id], "chat"))
              .map((agent) => (
                <ReviewWith
                  key={agent.id}
                  area={newChatArea([agent.id], lead?.id)}
                  name={agentName(agent)}
                  text={text}
                  open={() => setPicked([agent.id])}
                />
              ))}
          </div>
        </>
      )}
    </div>
  );
}

function ReviewWith({
  area,
  name,
  text,
  open,
}: {
  area: NewChatArea;
  name: string;
  text: string;
  open: () => void;
}) {
  const offer = useOfferDraft(area);
  return (
    <Button
      onClick={() => {
        if (text) offer(text, { review: true });
        open();
      }}
    >
      {t("Review for {name}", { name })}
    </Button>
  );
}

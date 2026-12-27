import { DraftOffer, useOfferDraft } from "./draft-offer";
import { useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button, ErrorNote, Waiting, cx } from "@/kit";
import { FirstTask } from "@/features/agents/first-task";
import { useQueryValue } from "@/shell/router";
import { Face, useAgents } from "@/features/agents/use-agents";
import { Starting } from "./starting";
import { Composer, useDraftText, type ComposerHandle } from "./composer";
import { useDrop } from "./conversation";
import { useDesktopDrop } from "./desktop-drop";
import { useStartChat } from "./send";
import { agentName } from "@/features/agents/names";
import { LookOnly } from "@/shell/look-only";
import { useMay } from "@/shell/role";
import { TeamButton } from "./team";
import { ImportChat } from "./history-import";
import { Audience } from "./audience";

/** A fresh page: who it is for, and where to write. */
export function NewChat() {
  const [asked] = useQueryValue("with");
  return <ComposeTo key={asked ?? ""} asked={asked} />;
}

function ComposeTo({ asked }: { asked: string | null }) {
  const { team, lead, query } = useAgents();
  const [picked, setPicked] = useState<string[]>(() => (asked ? [...new Set(asked.split(","))] : []));
  const [text, setText] = useQueryValue("text");
  const draft = useDraftText("new");
  const setDraft = useOfferDraft("new");
  const writes = useMay("conversations.create");
  // Older links can suggest words but never displace an existing draft or pick up its files.
  useEffect(() => {
    if (!text || !writes) return;
    setDraft(text, { review: true });
    setText(null);
  }, [text, setText, setDraft, writes]);
  const start = useStartChat();
  const chosen = picked.length
    ? picked.flatMap((id) => team.find((a) => a.id === id) ?? [])
    : lead
      ? [lead]
      : [];
  const toggle = (id: string) => {
    const now = new Set(chosen.map((a) => a.id));
    if (now.has(id)) now.delete(id);
    else now.add(id);
    // Choosing a teammate means instead of the lead, unless the lead was chosen on purpose.
    if (!picked.length && lead && id !== lead.id) now.delete(lead.id);
    setPicked([...now]);
  };
  const only = chosen.length === 1 ? chosen[0] : undefined;
  // Files dropped here, from the browser or on the desktop window, go with the first message.
  const box = useRef<ComposerHandle>(null);
  const drop = useDrop((files) => box.current?.add(files));
  const zone = useDesktopDrop(box);
  // Empty recipients default to the lead on the server. Never substitute that person or silently
  // remove a participant if a chosen agent disappeared while the person was drafting.
  if (!query.data)
    return query.error ? <ErrorNote error={query.error} onRetry={() => void query.refetch()} /> : <Waiting />;
  if (picked.length && chosen.length !== picked.length)
    return (
      <div className="m-auto max-w-md space-y-3 p-5" role="status">
        <p>{t("An agent you chose is no longer available. Your draft has not been sent.")}</p>
        <Button onClick={() => setPicked(chosen.map((a) => a.id))}>{t("Review recipients")}</Button>
      </div>
    );
  return (
    <div
      data-drop-zone={writes ? zone : undefined}
      {...(writes ? drop.on : {})}
      className="flex h-full flex-col overflow-y-auto px-6 pb-[12vh] narrow:px-3 narrow:pb-3"
    >
      <div className="mx-auto my-auto w-full max-w-[42rem] py-5 [&_textarea]:min-h-20">
        <h2 className="mb-5 text-[2rem] leading-tight tracking-tight font-semibold text-balance narrow:px-1">
          {only && !only.lead
            ? t("What should {name} work on?", { name: agentName(only) })
            : t("What should we work on?")}
        </h2>
        <div className="flex flex-wrap items-center justify-between gap-1">
          <Audience />
          {writes && <ImportChat agents={chosen} />}
        </div>
        {writes && (
          <DraftOffer
            area="new"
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
            draftKey="new"
            recipients={chosen}
            placeholder={
              only
                ? t("Message {name}", { name: agentName(only) })
                : chosen[0]
                  ? t("Message {name} or @mention another agent", { name: agentName(chosen[0]) })
                  : t("Message everyone here")
            }
            team={team}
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
          !draft &&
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
        {team.length > 1 && (
          <div role="group" aria-label={t("Who it is for")} className="mt-4 flex flex-wrap gap-1.5">
            <TeamButton />
            {team.map((a) => {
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

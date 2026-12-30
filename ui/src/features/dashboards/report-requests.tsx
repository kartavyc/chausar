import { FilePenLine } from "lucide-react";
import type { Dashboard } from "@/contracts";
import { useState } from "react";
import { useHasAll, useWorkspace } from "@/engine";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { t } from "@/i18n";
import { Button, Field, Menu, Textarea, cx } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { ReportAssistant } from "./report-assistant";
import { ReportSources } from "./report-sources";
import { starter, topics, workspaceDay, requestFor, type Topic } from "./report-starters";

export function StarterChoices({ selected, choose }: { selected?: Topic; choose: (topic: Topic) => void }) {
  return (
    <div className="flex min-w-0 flex-wrap gap-2">
      {topics.map((topic) => (
        <Button
          key={topic}
          size="sm"
          aria-pressed={selected === undefined ? undefined : selected === topic}
          className={cx(
            "h-auto! min-h-8 max-w-full whitespace-normal! py-1",
            selected === topic && "bg-hover! border-fg!",
          )}
          onClick={() => choose(topic)}
        >
          {starter(topic).title}
        </Button>
      ))}
    </div>
  );
}

type Draft = { request: string; context: string; edited?: boolean };
const chat = ["conversations.create", "messages.send"] as const;

export function ReportRequests({
  boards,
  start,
}: {
  boards?: Dashboard[];
  start?: (board: Dashboard, topic: Topic) => void;
}) {
  const { timezone } = useWorkspace();
  const can = useCan();
  const available = useHasAll(chat);
  const offer = useOfferDraft("new");
  const [topic, select] = useState<Topic>();
  const [drafts, set] = useState<Partial<Record<Topic, Draft>>>({});
  const ask = available && chat.every(can);
  const write = !!boards?.length && !!start;
  if (!ask && !write) return null;
  const draft = topic && drafts[topic];
  const change = (patch: Partial<Draft>) => {
    if (topic && draft) set({ ...drafts, [topic]: { ...draft, ...patch } });
  };
  const optional = topic === "day" || topic === "figures";
  const missing =
    draft &&
    ((!optional && !draft.context.trim() && t("Fill in the details above first.")) ||
      (!draft.request.trim() && t("Write your request first.")));
  return (
    <section className="mb-5 @container" aria-label={t("Reports and briefings")}>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <h2 className="font-semibold">{t("Reports and briefings")}</h2>
        <StarterChoices
          selected={topic}
          choose={(key) => {
            if (!drafts[key])
              set({
                ...drafts,
                [key]: { request: requestFor(key, workspaceDay(timezone), timezone), context: "" },
              });
            select(key === topic ? undefined : key);
          }}
        />
      </div>
      {topic && write && (
        <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1">
          <Menu
            align="start"
            trigger={<Button icon={FilePenLine}>{t("Write on a dashboard")}</Button>}
            label={t("Choose a dashboard")}
            items={[
              { heading: t("Choose a dashboard") },
              ...boards.map((board) => ({ label: t(board.title), onSelect: () => start(board, topic) })),
            ]}
          />
          <span className="text-sm text-fg2">{t("Pick records and write it yourself. No AI needed.")}</span>
        </div>
      )}
      {topic && ask && draft && (
        <div
          key={topic}
          className="mt-4 grid min-w-0 grid-cols-1 gap-5 border-b border-line pb-5 @3xl:grid-cols-[3fr_2fr]"
        >
          <div className="min-w-0 space-y-3">
            <Field label={starter(topic).context} optional={optional}>
              <Textarea
                rows={2}
                required={!optional}
                value={draft.context}
                onChange={(e) => change({ context: e.target.value })}
              />
            </Field>
            <Field label={t("Request for your AI")}>
              <Textarea
                rows={5}
                maxRows={10}
                value={draft.request}
                onChange={(e) => change({ request: e.target.value, edited: true })}
              />
            </Field>
            <p className="text-sm text-fg2">
              {t("Review the draft in chat before sending. The records shown here aren’t attached.")}
            </p>
            <div className="flex flex-wrap gap-2">
              {write && (
                <ReportAssistant
                  topic={topic}
                  why={missing}
                  context={draft.context}
                  edited={draft.edited ? draft.request : undefined}
                />
              )}
              <Button
                why={missing}
                onClick={() => {
                  offer([draft.context.trim(), draft.request.trim()].filter(Boolean).join("\n\n"));
                  go("/chat/new");
                }}
              >
                {t("Open as draft")}
              </Button>
            </div>
          </div>
          <ReportSources topic={topic} />
        </div>
      )}
    </section>
  );
}

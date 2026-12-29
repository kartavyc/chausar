import { CalendarClock, ChevronRight, Mail } from "lucide-react";
import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Section } from "@/kit";
import { go } from "@/shell/router";
import { incomingReply } from "./mail-output";
import { ACROSS, type Def } from "./model";
import { StepIcon } from "./step-icon";
import { nameOf } from "./words";
import { Problems } from "./step-panel";
import { problemWords } from "./tool-input-words";

type Starter = {
  icon: typeof Mail;
  title: string;
  about: string;
  setup: string;
  sample: string;
  definition: Def;
};

export function starters(): Starter[] {
  const reply = t("Thanks for your email. I’ll check the details and get back to you.");
  const question = t("What is the most important thing to finish today?");
  return [
    {
      icon: Mail,
      title: t("Draft a reply to new email"),
      about: t("Save a reply in Inbox for you to edit. Nothing is sent."),
      setup: t(
        "This covers all connected email accounts. Open the first step to choose one account or filter by sender.",
      ),
      sample: reply,
      definition: {
        nodes: [
          {
            id: "start",
            kind: "trigger",
            title: t("New email"),
            config: { on: "message", channel: "any_email" },
          },
          {
            id: "draft",
            kind: "tool",
            title: t("Draft a reply to the incoming email"),
            config: { tool: "inbox.draft", input: { ...incomingReply(), text: reply } },
            position: { x: ACROSS, y: 0 },
          },
        ],
        edges: [{ from: "start", to: "draft" }],
      },
    },
    {
      icon: CalendarClock,
      title: t("Set a weekday priority"),
      about: t("At 9 am on weekdays, ask for one priority and keep it in the run history."),
      setup: t("Uses your workspace time zone. Open the first step to change the time."),
      sample: question,
      definition: {
        nodes: [
          {
            id: "start",
            kind: "trigger",
            title: t("Weekday mornings"),
            config: {
              on: "schedule",
              schedule: { cron: "0 9 * * 1-5" },
              catch_up: "skip",
              skip_if_running: true,
            },
          },
          {
            id: "priority",
            kind: "human",
            title: t("Choose a priority"),
            config: {
              question,
              fields: [{ id: "goal", kind: "text", label: t("Today’s priority"), required: true }],
              choices: [{ id: "keep", label: t("Save") }],
            },
            position: { x: ACROSS, y: 0 },
          },
          {
            id: "result",
            kind: "end",
            title: t("Keep the answer"),
            config: { result: "{{ nodes.priority.output.values.goal }}" },
            position: { x: 2 * ACROSS, y: 0 },
          },
        ],
        edges: [
          { from: "start", to: "priority" },
          { from: "priority", port: "keep", to: "result" },
        ],
      },
    },
  ];
}

export function Starters() {
  const [selected, choose] = useState<Starter>();
  return (
    <Section title={t("Start from a template")} className="mt-6">
      <div className="divide-y divide-line">
        {starters().map((item) => (
          <button
            key={item.title}
            type="button"
            className="flex w-full items-center gap-3 rounded-md px-2 py-3 text-left hover:bg-hover"
            onClick={() => choose(item)}
          >
            <item.icon size={18} className="shrink-0 text-fg2" aria-hidden />
            <span className="min-w-0 flex-1">
              <span className="block font-medium">{item.title}</span>
              <span className="block text-sm text-fg2">{item.about}</span>
            </span>
            <ChevronRight size={16} className="shrink-0 text-mute" aria-hidden />
          </button>
        ))}
      </div>
      {selected && <Template item={selected} close={() => choose(undefined)} />}
    </Section>
  );
}

function Template({
  item: { title, definition, about, setup, sample },
  close,
}: {
  item: Starter;
  close: () => void;
}) {
  const check = useOp("workflows.validate", { definition }, { topics: ["connections"] });
  const save = useAction("workflows.save", { quiet: true, onSuccess: (w) => go(`/workflows/${w.id}`) });
  return (
    <Dialog
      open
      title={title}
      about={about}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" busy={save.isPending} onClick={() => save.mutate({ title, definition })}>
            {t("Create draft")}
          </Button>
        </>
      }
    >
      <p>{setup}</p>
      <ol className="my-4 space-y-2">
        {definition.nodes.map((step, i) => (
          <li key={step.id} className="flex items-center gap-2">
            <span className="nums text-mute">{i + 1}.</span>
            <StepIcon step={step} />
            <span className="min-w-0 font-medium">{nameOf(step)}</span>
          </li>
        ))}
      </ol>
      <blockquote className="border-l-2 border-field pl-3 text-fg2">{sample}</blockquote>
      <p className="mt-4 text-sm text-mute">
        {t("You can edit every step. It does not run until you make it live.")}
      </p>
      {!!check.data?.problems.length && <Problems list={check.data.problems.map(problemWords)} />}
      {check.error && <ErrorNote error={check.error} onRetry={() => void check.refetch()} />}
      {save.error && <ErrorNote error={save.error} />}
    </Dialog>
  );
}

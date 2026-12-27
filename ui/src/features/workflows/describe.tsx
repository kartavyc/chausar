/** Making a workflow by saying what should happen. The draft is kept by the engine, so a reload does not lose it. */
import { useState } from "react";
import type { WorkflowDraft } from "@/contracts";
import { useAction, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Page, Section, Textarea, toastError } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { go, useQueryValue } from "@/shell/router";
import { Drafting, Questions } from "./ask-side";
import { Canvas } from "./canvas";
import { defOf } from "./model";
import { useNames } from "./names";
import { Outline } from "./outline";
import { Problems } from "./step-panel";

const examples = [
  "Every weekday at 9, list the invoices that are overdue and ask me which ones to chase",
  "When a message comes in about a price, write a reply and show it to me first",
  "When a new customer is added, look up their website and note what they do",
];

export default function DescribeScreen() {
  const [id, setId] = useQueryValue("draft");
  const [said, setSaid] = useQueryValue("say");
  const [typed, setText] = useState(said);
  const ask = useAction("workflows.draft", {
    onSuccess: (d) => {
      setSaid(null);
      setId(d.id);
    },
  });
  const blank = useBlank();
  const draft = useOp(
    "workflows.draft_get",
    { id: id ?? "" },
    { enabled: Boolean(id), topics: ["workflow_drafts"] },
  );
  const text = typed ?? draft.data?.prompt ?? "";
  const send = () => text.trim() && ask.mutate({ prompt: text.trim() });
  const done = draft.data?.state === "ready";
  return (
    <Page
      title={t("New workflow")}
      up={{ to: "/workflows", label: t("Workflows") }}
      width={done ? "wide" : undefined}
      actions={<Button onClick={blank}>{t("Start with an empty one")}</Button>}
    >
      <form
        className="flex flex-col items-start gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        <label htmlFor="describe" className="text-md font-medium">
          {t("What should happen, and when?")}
        </label>
        <Textarea
          id="describe"
          autoFocus
          className="min-h-24 w-full"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              send();
            }
          }}
        />
        <Button
          type="submit"
          kind={done ? "plain" : "primary"}
          busy={ask.isPending || draft.data?.state === "writing"}
          why={text.trim() ? undefined : t("Write what should happen.")}
        >
          {id ? t("Write it again") : t("Write it")}
        </Button>
      </form>
      {!id && (
        <Section title={t("For example")} className="mt-8">
          <ul className="flex flex-col items-start gap-1">
            {examples.map((x) => (
              <li key={x}>
                <button
                  type="button"
                  onClick={() => setText(t(x))}
                  className="-ml-2 rounded-md px-2 py-1 text-left text-fg2 hover:bg-hover hover:text-fg"
                >
                  {t(x)}
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}
      {id && (
        <Drafting key={id} id={id} className="mt-8 border-t border-line pt-5">
          {(d) => <Ready draft={d} />}
        </Drafting>
      )}
    </Page>
  );
}

/** Starts an empty workflow with only its start, and opens it. */
export function useBlank() {
  const call = useCall();
  return () =>
    void call("workflows.save", {
      title: t("New workflow"),
      definition: {
        nodes: [
          { id: "start", kind: "trigger", title: "", config: { on: "manual" }, position: { x: 0, y: 0 } },
        ],
        edges: [],
      },
    }).then((w) => go(`/workflows/${w.id}`), toastError);
}

function Ready({ draft }: { draft: WorkflowDraft }) {
  const names = useNames();
  const narrow = useNarrow();
  const [picked, setPicked] = useState<string[]>([]);
  const d = draft.draft;
  const save = useAction("workflows.save", { onSuccess: (w) => go(`/workflows/${w.id}`) });
  if (!d) return null;
  const def = defOf(d.definition);
  return (
    <div className="flex flex-col gap-4">
      <h2 className="text-md font-semibold">{d.title}</h2>
      <p className="max-w-[44rem] whitespace-pre-wrap text-pretty">{d.explanation}</p>
      <Questions list={d.questions} />
      {d.problems.length > 0 && <Problems list={d.problems} />}
      <div className="flex gap-2">
        <Button
          kind="primary"
          busy={save.isPending}
          onClick={() => save.mutate({ title: d.title, description: draft.prompt, definition: d.definition })}
        >
          {t("Keep it")}
        </Button>
      </div>
      <p className="-mt-2 text-sm text-mute">{t("It does not run until you make it live.")}</p>
      {narrow ? (
        <Outline def={def} names={names} selected={picked} onSelect={setPicked} />
      ) : (
        <div className="h-[26rem] overflow-hidden rounded-lg border border-line">
          <Canvas small def={def} names={names} selected={picked} onSelect={setPicked} />
        </div>
      )}
    </div>
  );
}

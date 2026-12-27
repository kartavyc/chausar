import { Clapperboard, Play, Trash2, Workflow, X } from "lucide-react";
import { useState } from "react";
import type { WorkflowDefinition } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, Facts, IconButton, List, Load, Row, Section, Time, confirm, toast } from "@/kit";
import { go } from "@/shell/router";
import { useMay } from "@/shell/role";
import type { RecordedStep } from "./lesson";
import { TeachRecording } from "./teach";
import { host, stepWords } from "./words";

/** What was done in a tab: look, play it again, turn it into a workflow, or take it away. */
export function Recordings({
  open,
  selected,
}: {
  open: (tab: string | null) => void;
  selected: string | null;
}) {
  const list = useOp("browser.recordings", {}, { topics: ["browser_steps", "browser_tabs"] });
  return (
    <div className="flex h-full min-h-0 narrow:flex-col">
      <div className="min-w-0 flex-1 overflow-y-auto px-6 pb-10 pt-3 narrow:px-4">
        <Section title={t("Recordings")}>
          <Load
            query={list}
            empty={
              <Empty icon={Clapperboard} title={t("Nothing recorded yet")}>
                {t("When an agent works in the browser, its steps are kept here.")}
              </Empty>
            }
          >
            {(all) => (
              <List>
                {all.map((r) => (
                  <Row
                    key={r.tab}
                    title={r.title || host(r.first_url)}
                    sub={`${tn(r.steps, "1 step", "{n} steps")} · ${host(r.first_url)}${r.consequential ? ` · ${t("sends or pays")}` : ""}`}
                    selected={r.tab === selected}
                    onOpen={() => open(r.tab)}
                    meta={<Time at={r.last_at} />}
                  />
                ))}
              </List>
            )}
          </Load>
        </Section>
      </div>
      {selected && (
        <aside className="min-h-0 w-[26rem] shrink-0 overflow-y-auto border-l border-line narrow:w-full narrow:border-0">
          <Steps key={selected} tab={selected} close={() => open(null)} />
        </aside>
      )}
    </div>
  );
}

function Steps({ tab, close }: { tab: string; close: () => void }) {
  const rec = useOp("browser.recordings", {}, { topics: ["browser_steps"] });
  const steps = useOp("browser.steps", { tab }, { topics: ["browser_steps"] });
  const mayPlay = useMay("browser.replay");
  const mayRemove = useMay("browser.recording_remove");
  const saveAllowed = useMay("workflows.save");
  const mayMake = useMay("browser.to_workflow") && saveAllowed;
  const [drafted, setDrafted] = useState<{ id: string; title: string } | null>(null);
  const play = useAction("browser.replay", {
    onSuccess: (r) => toast(t("Repeated {n} steps", { n: String((r as { steps?: number }).steps ?? 0) })),
  });
  const make = useAction("browser.to_workflow");
  const save = useAction("workflows.save", { onSuccess: (w) => setDrafted({ id: w.id, title: w.title }) });
  const remove = useAction("browser.recording_remove", {
    onSuccess: () => {
      toast(t("Recording removed"));
      close();
    },
  });
  const r = rec.data?.find((x) => x.tab === tab);
  const reviewed = steps.error ? undefined : steps.data?.at(-1)?.id;
  return (
    <div className="flex flex-col">
      <header className="flex items-center gap-1 border-b border-line px-4 py-2">
        <div className="min-w-0 flex-1">
          <h2 className="truncate font-semibold">{r?.title || host(r?.first_url ?? "") || t("Recording")}</h2>
          <p className="truncate text-sm text-mute">{r && tn(r.steps, "1 step", "{n} steps")}</p>
        </div>
        <IconButton icon={X} label={t("Close")} onClick={close} />
      </header>
      <div className="flex flex-col gap-4 p-4">
        <div className="flex flex-wrap gap-2">
          {steps.data && !steps.error && <TeachRecording steps={steps.data} />}
          {mayPlay && reviewed !== undefined && (
            <Button
              icon={Play}
              busy={play.isPending}
              onClick={async () => {
                const n = steps.data?.length ?? 0;
                if (
                  await confirm({
                    title: t("Repeat these {n} steps?", { n: String(n) }),
                    about: r?.consequential
                      ? t("Some of them send, publish or pay. Each of those asks again, as if it were new.")
                      : t("It opens the page again and does the same things, in a new tab."),
                    action: t("Repeat them"),
                  })
                )
                  play.mutate({ from: tab, expected_last: reviewed });
              }}
            >
              {t("Repeat")}
            </Button>
          )}
          {mayMake && reviewed !== undefined && (
            <Button
              icon={Workflow}
              busy={make.isPending || save.isPending}
              onClick={() =>
                make.mutate(
                  {
                    tab,
                    expected_last: reviewed,
                    title: r?.title ? t("Repeat: {title}", { title: r.title }) : null,
                  },
                  {
                    onSuccess: (w) =>
                      save.mutate({
                        title: (w as { title: string }).title,
                        definition: (w as { definition: WorkflowDefinition }).definition,
                        note: t("Made from a recording of the browser"),
                      }),
                  },
                )
              }
            >
              {t("Make a workflow")}
            </Button>
          )}
          {mayRemove && (
            <IconButton
              icon={Trash2}
              label={t("Remove this recording")}
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Remove this recording?"),
                    about: t("The steps are deleted for good. The page and the tab stay."),
                    action: t("Remove it"),
                    danger: true,
                  })
                )
                  remove.mutate({ tab });
              }}
            />
          )}
        </div>
        {mayMake && reviewed !== undefined && (
          <p className="text-sm text-fg2">
            {t("The draft includes page addresses and entered values. Teach a task to leave them out.")}
          </p>
        )}
        {drafted && (
          <p role="status" className="rounded-md border border-line p-3 text-sm">
            {t("Saved as a draft: {title}. Nothing runs until you check it and publish it.", {
              title: drafted.title,
            })}{" "}
            <Button size="sm" onClick={() => go(`/workflows/${drafted.id}`)}>
              {t("Open the draft")}
            </Button>
          </p>
        )}
        <Load query={steps} empty={<p className="text-fg2">{t("No steps.")}</p>}>
          {(all) => (
            <ol className="flex flex-col gap-1">
              {all.map((s, n) => (
                <li key={s.id} className="flex gap-3 py-1">
                  <span className="nums w-6 shrink-0 text-right text-mute">{n + 1}</span>
                  <StepSummary step={s} first={n === 0} />
                  <Time at={s.at} className="shrink-0 text-mute" />
                </li>
              ))}
            </ol>
          )}
        </Load>
        {r && (
          <Facts
            className="text-sm"
            rows={[
              [t("Started at"), host(r.first_url)],
              [t("Done by"), r.by.map(who).join(", ")],
            ]}
          />
        )}
      </div>
    </div>
  );
}
const who = (by: string) => (by === "owner" ? t("You") : by.startsWith("agent:") ? t("An agent") : by);

// Keep sensitive addresses and typed values out of the list until the reader
// opens this step. A recording is data only, including field and page names.
function StepSummary({ step, first }: { step: RecordedStep; first: boolean }) {
  const action = (step.action ?? {}) as { op?: string; input?: Record<string, unknown> };
  const input = action.input ?? {};
  const text = (v: unknown) => (typeof v === "string" ? v : "");
  const strings = (v: unknown) => (Array.isArray(v) ? v.map(text) : []);
  const values = [
    text(input.url) || (first ? step.url : ""),
    text(input.text),
    text(input.key),
    ...strings(input.values),
    ...strings(input.files),
  ].filter(Boolean);
  const summary = stepWords(action);
  const [open, setOpen] = useState(false);
  return (
    <div className="min-w-0 flex-1 wrap-anywhere">
      {summary}
      {values.length > 0 && (
        <details className="text-sm" onToggle={(e) => setOpen(e.currentTarget.open)}>
          <summary className="cursor-pointer text-fg2">{t("Review saved inputs")}</summary>
          {open &&
            values.map((v, i) => (
              <p
                dir="auto"
                className="my-1 max-h-44 overflow-auto rounded-md bg-inner px-2 py-1 whitespace-pre-wrap"
                key={i}
              >
                {v}
              </p>
            ))}
        </details>
      )}
    </div>
  );
}

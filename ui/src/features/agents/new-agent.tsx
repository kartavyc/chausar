import { SpokenText } from "@/features/chat/spoken-text";
import { ChevronLeft } from "lucide-react";
import { type FormEvent, useState } from "react";
import { type AgentCreate, type AgentTemplate, useAction, useOp, useHas } from "@/engine";
import { language, t } from "@/i18n";
import { Avatar, Button, Choices, Dialog, ErrorNote, Field, Input, List, Row, confirm } from "@/kit";
import { go } from "@/shell/router";
import { StartingChoices } from "./defaults";
import { autonomy, autonomyNotice, autonomyOptions } from "./words";

/** Say what is needed, or start from a common job; then check it and add. */
export function NewAgent({ onClose }: { onClose: () => void }) {
  const [words, setWords] = useState("");
  const [draft, setDraft] = useState<AgentCreate | null>(null);
  const has = useHas("agents.defaults");
  const defaults = useOp("agents.defaults", {}, { enabled: has, topics: ["workspaces"] });
  const values = has &&
    defaults.data && {
      plan_first: draft?.plan_first ?? defaults.data.plan_first,
      steer: draft?.steer ?? defaults.data.steer,
      notify: draft?.notify ?? defaults.data.notify,
    };
  const waiting = has && (!values || Boolean(defaults.error));
  const templates = useOp("agents.templates", {});
  const write = useAction("agents.draft", { onSuccess: setDraft });
  const create = useAction("agents.create", { onSuccess: (a) => go(`/agents/${a.id}`, { replace: true }) });
  const ask = (e: FormEvent) => {
    e.preventDefault();
    if (words.trim()) write.mutate({ prompt: words.trim() });
  };
  if (draft)
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && onClose()}
        title={t("Check and add")}
        actions={
          <>
            <Button icon={ChevronLeft} className="mr-auto" kind="ghost" onClick={() => setDraft(null)}>
              {t("Back")}
            </Button>
            <Button kind="primary" type="submit" form="agent" busy={create.isPending} disabled={waiting}>
              {t("Add {name}", { name: draft.name || t("agent") })}
            </Button>
          </>
        }
      >
        <form
          id="agent"
          className="flex flex-col gap-4"
          onSubmit={async (e) => {
            e.preventDefault();
            if (waiting || create.isPending) return;
            const input = values ? { ...draft, ...values } : draft;
            if (
              input.autonomy === "autonomous" &&
              !(await confirm({
                title: t("Add {name} with these permissions?", { name: input.name?.trim() || t("agent") }),
                about: (
                  <>
                    {t(autonomy.autonomous.about)}
                    <span className="mt-3 block">{autonomyNotice()}</span>
                  </>
                ),
                action: t("Allow and add"),
              }))
            )
              return;
            create.mutate({ ...input, origin: `first-task:${language()}` });
          }}
        >
          {create.error && <ErrorNote error={create.error} />}
          <div className="flex gap-3">
            <Field label={t("Name")} className="flex-1">
              <Input
                required
                value={draft.name ?? ""}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              />
            </Field>
            <Field label={t("Job")} className="flex-1">
              <SpokenText single value={draft.role ?? ""} write={(role) => setDraft({ ...draft, role })} />
            </Field>
          </div>
          <Field label={t("How it should work")}>
            <SpokenText
              rows={6}
              value={draft.instructions ?? ""}
              write={(instructions) => setDraft({ ...draft, instructions })}
            />
          </Field>
          <div>
            <p className="mb-1 font-medium">{t("How far it goes alone")}</p>
            <p className="mb-2 text-sm text-fg2">{autonomyNotice()}</p>
            <Choices
              label={t("How far it goes alone")}
              value={draft.autonomy ?? "prepare"}
              onChange={(autonomy) => setDraft({ ...draft, autonomy })}
              options={autonomyOptions()}
            />
          </div>
          {values && (
            <div className="border-t border-line pt-4">
              <p className="mb-3 font-medium">{t("Choices for this agent")}</p>
              <StartingChoices value={values} change={(choice) => setDraft({ ...draft, ...choice })} />
            </div>
          )}
          {has && defaults.error && (
            <ErrorNote error={defaults.error} onRetry={() => void defaults.refetch()} />
          )}
        </form>
      </Dialog>
    );
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={t("New agent")}>
      <form onSubmit={ask}>
        <SpokenText
          autoFocus
          rows={3}
          value={words}
          write={setWords}
          aria-label={t("What should it take care of?")}
          placeholder={t("What should it take care of? For example: chase unpaid invoices every morning")}
          onKeyDown={(e) => e.key === "Enter" && (e.metaKey || e.ctrlKey) && ask(e)}
        />
        {write.error && (
          <ErrorNote
            className="mt-3"
            error={write.error}
            action={
              <Button size="sm" onClick={() => setDraft({ name: "", instructions: words.trim() })}>
                {t("Write it myself")}
              </Button>
            }
          />
        )}
        <div className="mt-3 flex justify-end">
          <Button kind="primary" type="submit" busy={write.isPending} disabled={!words.trim()}>
            {t("Set it up")}
          </Button>
        </div>
      </form>
      {Boolean(templates.data?.length) && (
        <>
          <h3 className="mt-4 text-sm text-mute">{t("Or start from a common job")}</h3>
          <List className="mt-1">
            {templates.data?.map((x) => (
              <Start key={x.id} x={x} onPick={() => setDraft(x.agent)} />
            ))}
          </List>
        </>
      )}
    </Dialog>
  );
}
const Start = ({ x, onPick }: { x: AgentTemplate; onPick: () => void }) => (
  <Row lead={<Avatar name={x.agent.name ?? "?"} />} title={x.agent.name} sub={x.summary} onOpen={onPick} />
);

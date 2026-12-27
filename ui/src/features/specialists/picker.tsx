import { useState } from "react";
import type { SpecialistIdea } from "@/contracts";
import { useAction, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Avatar, Button, Dialog, ErrorNote, Field, Input, List, Row, Textarea, toast } from "@/kit";
import { agentName, passesFor } from "@/features/agents/names";
import { useOwner } from "@/shell/role";
import { Examples } from "./examples";

function templates(): SpecialistIdea[] {
  return [
    {
      name: t("Reply writer"),
      role: t("Drafts replies to customer questions."),
      instructions: t(
        "Use the details I give you. Draft a short reply, flag missing facts and leave it for me to send.",
      ),
    },
    {
      name: t("Work planner"),
      role: t("Turns a list of commitments into a daily plan."),
      instructions: t(
        "Group the work I describe by deadline. Flag conflicts, suggest what can wait and ask before assuming a date.",
      ),
    },
    {
      name: t("Offer reviewer"),
      role: t("Checks a proposal from the buyer’s point of view."),
      instructions: t(
        "Read the proposal I share. Point out unclear promises and missing evidence. Suggest one specific change for each.",
      ),
    },
  ];
}

export function SpecialistPicker({ onCreated }: { onCreated?: (id: string) => void }) {
  const [open, setOpen] = useState(false);
  const ws = useWorkspace();
  const owner = useOwner();
  const canCreate = useHas("agents.create");
  if (!owner || !canCreate) return null;
  return (
    <>
      <Button size="sm" kind="ghost" onClick={() => setOpen(true)}>
        {t("Choose a specialist")}
      </Button>
      {open && <Picker key={ws.id} close={() => setOpen(false)} onCreated={onCreated} />}
    </>
  );
}

function Picker({ close, onCreated }: { close: () => void; onCreated?: (id: string) => void }) {
  const [ideas, setIdeas] = useState<SpecialistIdea[] | null>(null);
  const [examples, setExamples] = useState(false);
  const [draft, setDraft] = useState<SpecialistIdea>();
  const ws = useWorkspace();
  const create = useAction("agents.create", {
    quiet: true,
    onSuccess: (a) => {
      close();
      toast(t("Added {name} to Agents.", { name: agentName(a) }));
      onCreated?.(a.id);
    },
  });
  const skip = (
    <Button kind="ghost" className="mr-auto" disabled={create.isPending} onClick={close}>
      {t("Skip")}
    </Button>
  );
  if (examples)
    return (
      <Examples
        close={close}
        finish={(result) => {
          setIdeas(result?.filter((idea) => !passesFor(idea.name)) ?? null);
          setExamples(false);
        }}
      />
    );
  if (draft)
    return (
      <Dialog
        key="review"
        open
        onOpenChange={(o) => !o && !create.isPending && close()}
        title={t("Review specialist")}
        about={t(
          "In {workspace}, this specialist will start in Suggest mode with skills off. Your examples are not attached.",
          { workspace: ws.name },
        )}
        actions={
          <>
            {skip}
            <Button disabled={create.isPending} onClick={() => setDraft(undefined)}>
              {t("Back")}
            </Button>
            <Button
              kind="primary"
              busy={create.isPending}
              disabled={!draft.name.trim() || !draft.role.trim() || !draft.instructions.trim()}
              onClick={() =>
                create.mutate({
                  name: draft.name.trim(),
                  role: draft.role.trim(),
                  instructions: draft.instructions.trim(),
                  autonomy: "suggest",
                  skills: ["@none"],
                  // The restricted import profile. An empty tool list would allow every tool.
                  tools: ["view.show"],
                  network: false,
                  plan_first: true,
                })
              }
            >
              {t("Create specialist")}
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-4">
          {create.error && <ErrorNote error={create.error} />}
          <Field label={t("Name")}>
            <Input
              autoFocus
              maxLength={60}
              disabled={create.isPending}
              value={draft.name}
              onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            />
          </Field>
          <Field label={t("Job")}>
            <Textarea
              rows={2}
              disabled={create.isPending}
              value={draft.role}
              onChange={(e) => setDraft({ ...draft, role: e.target.value })}
            />
          </Field>
          <Field label={t("How it should work")}>
            <Textarea
              disabled={create.isPending}
              value={draft.instructions}
              onChange={(e) => setDraft({ ...draft, instructions: e.target.value })}
            />
          </Field>
          <p className="text-sm text-fg2">
            {t("Check for private details or unwanted instructions. Creating a specialist starts no work.")}
          </p>
        </div>
      </Dialog>
    );
  const options = ideas ?? [];
  const defaults = templates().filter(
    (x) => !options.some((y) => y.name.trim().toLowerCase() === x.name.toLowerCase()),
  );
  return (
    <Dialog
      key="list"
      open
      onOpenChange={(o) => !o && close()}
      title={t("Choose a specialist")}
      about={t("Pick one to review and edit. You can skip and come back in Agents.")}
      actions={skip}
    >
      <div aria-live="polite">
        {ideas && !ideas.length && (
          <p className="mb-3">{t("No suggestions this time. You can still choose a template.")}</p>
        )}
        <List>
          {[...options, ...defaults].slice(0, 3).map((x, i) => (
            <Row
              key={x.name}
              stack
              lead={<Avatar name={x.name} />}
              title={x.name}
              sub={x.role}
              meta={i < options.length ? t("From examples") : t("Template")}
              onOpen={() => {
                create.reset();
                setDraft(x);
              }}
            />
          ))}
        </List>
      </div>
      <div className="mt-4 flex flex-col items-start gap-2 border-t border-line pt-4">
        <p className="text-sm text-fg2">
          {t(
            "For personal suggestions, preview recent requests from a file you choose. Nothing goes to AI without your agreement.",
          )}
        </p>
        <Button onClick={() => setExamples(true)}>{t("Preview recent requests")}</Button>
        {!!options.length && (
          <Button kind="ghost" onClick={() => setIdeas(null)}>
            {t("Use templates instead")}
          </Button>
        )}
      </div>
    </Dialog>
  );
}

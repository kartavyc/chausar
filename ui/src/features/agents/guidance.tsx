import { ChevronRight, MessageSquareText } from "lucide-react";
import { useState } from "react";
import type { Agent, AgentGuidance, WorkspaceGuidance } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, toast } from "@/kit";
import { go } from "@/shell/router";
import { ProfileField } from "./profile-field";

function useGuidance(a?: Agent) {
  const enabled = useHasAll(["agents.guidance", "agents.set_guidance"]);
  return useOp("agents.guidance", a ? { agent_id: a.id } : {}, { enabled, topics: ["workspaces"] });
}

/** The same editor opens from the team and from an individual agent. */
export function SharedGuidance({ agent }: { agent?: Agent }) {
  const ws = useWorkspace();
  const query = useGuidance(agent);
  const [open, show] = useState(false);
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  const data = query.data;
  if (!data || data.workspace_id !== ws.id || (agent && agent.workspace_id !== ws.id)) return null;
  const { instructions, personality } = data.shared;
  return (
    <>
      {agent ? (
        <div className="space-y-2 border-l-2 border-line pl-3 text-sm">
          {instructions.trim() && (
            <>
              <p className="font-medium">{t("Workspace instructions")}</p>
              <Preview text={instructions} />
              <p className="text-fg2">
                {agent.instructions
                  ? t("This agent follows both sets of instructions. Its own take priority if they differ.")
                  : t("This agent follows the workspace instructions.")}
              </p>
            </>
          )}
          {personality.trim() && (
            <>
              <p className="font-medium">
                {data.inherits_style ? t("Using workspace style") : t("Using this agent’s own style")}
              </p>
              <Preview text={data.inherits_style ? personality : (agent.personality ?? "")} />
            </>
          )}
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={() => show(true)}>
              {t("Shared instructions and style")}
            </Button>
            {personality.trim() && (
              <Button size="sm" kind="ghost" onClick={() => go(`/agents/${agent.id}?tab=details`)}>
                {t("Edit this agent’s style")}
              </Button>
            )}
          </div>
        </div>
      ) : (
        <button
          type="button"
          onClick={() => show(true)}
          className="mb-3 flex w-full items-center gap-3 rounded-lg border border-line bg-surface p-3 text-left hover:bg-hover"
        >
          <MessageSquareText size={18} aria-hidden className="shrink-0 text-fg2" />
          <span className="min-w-0 flex-1">
            <span className="block font-medium">{t("Shared instructions and style")}</span>
            <span className="block text-sm text-fg2 wrap-anywhere">
              {t("For current and future agents in {workspace}", { workspace: ws.name })}
            </span>
          </span>
          <ChevronRight size={16} aria-hidden className="shrink-0 text-mute" />
        </button>
      )}
      {open && <Edit key={ws.id} initial={data} close={() => show(false)} />}
    </>
  );
}

function Preview({ text }: { text: string }) {
  return (
    <p dir="auto" className="max-h-32 overflow-auto whitespace-pre-wrap wrap-anywhere">
      {text}
    </p>
  );
}

function Edit({ initial, close }: { initial: AgentGuidance; close: () => void }) {
  const ws = useWorkspace();
  // A notification can refresh the page while the owner is writing. Keep the version they reviewed.
  const [before] = useState(initial);
  const [draft, set] = useState(before.shared);
  const save = useAction("agents.set_guidance", {
    quiet: true,
    onSuccess: () => {
      toast(t("Saved for this workspace"));
      close();
    },
  });
  const shared: WorkspaceGuidance = {
    instructions: draft.instructions.trim(),
    personality: draft.personality.trim(),
  };
  const dirty =
    shared.instructions !== before.shared.instructions || shared.personality !== before.shared.personality;
  const styleLength = [...shared.personality].length;
  const instructionsLength = [...shared.instructions].length;
  return (
    <Dialog
      open
      title={t("Shared instructions and style")}
      onOpenChange={(v) => !v && !save.isPending && close()}
      actions={
        <>
          <Button kind="ghost" disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            disabled={!dirty || styleLength > 1200 || instructionsLength > 6000}
            onClick={() =>
              save.mutate({ workspace_id: before.workspace_id, expected: before.shared, shared })
            }
          >
            {t("Save for workspace")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <p className="text-sm text-fg2 wrap-anywhere">
          {t(
            "Everyone in {workspace} can see these words. Changes apply from the next reply. Tools and permissions stay the same.",
            { workspace: ws.name },
          )}
        </p>
        <Field
          label={t("Workspace reply style")}
          hint={t("Agents with their own style keep it. Clear this field to remove the shared style.")}
          error={styleLength > 1200 && t("Use up to 1,200 characters.")}
        >
          <Textarea
            dir="auto"
            rows={3}
            value={draft.personality}
            readOnly={save.isPending}
            placeholder={t("For example, use a warm tone and short sentences.")}
            onChange={(e) => set({ ...draft, personality: e.target.value })}
          />
        </Field>
        <Field
          label={t("Workspace instructions")}
          hint={t(
            "Every agent gets these instructions. An agent’s own instructions take priority if they differ.",
          )}
          error={instructionsLength > 6000 && t("Use up to 6,000 characters.")}
        >
          <Textarea
            dir="auto"
            rows={6}
            value={draft.instructions}
            readOnly={save.isPending}
            placeholder={t("For example, include a source for each estimate.")}
            onChange={(e) => set({ ...draft, instructions: e.target.value })}
          />
        </Field>
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

/** Keep the underlying text separate so a workspace style never becomes a local override on blur. */
export function ReplyStyle({ agent }: { agent: Agent }) {
  const { data, error } = useGuidance(agent);
  const shared = data?.shared.personality.trim();
  return (
    <div className="space-y-3">
      {error && <ErrorNote error={error} />}
      {shared && (
        <div className="space-y-1 border-l-2 border-line pl-3 text-sm">
          <p className="font-medium">
            {data?.inherits_style ? t("Using workspace style") : t("Workspace style replaced for this agent")}
          </p>
          <Preview text={shared} />
        </div>
      )}
      <ProfileField
        a={agent}
        field="personality"
        label={t("How it talks")}
        inherited={shared ? !!data?.inherits_style : undefined}
        hint={
          shared
            ? t("Enter a style just for this agent. Clear it to use the workspace style.")
            : t("For example: short and friendly, no jargon.")
        }
      />
    </div>
  );
}

import { useState } from "react";
import type { Agent, Skill } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { agentName } from "./names";

type Props = { agent: Agent; skill: Skill };

export function SkillCopies({ agent, skill }: Props) {
  const supported = useHasAll(["skills.folders", "skills.set_folders"]);
  const online = useStatus().state === "online";
  const workspace = useWorkspace().id;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const [open, show] = useState(false);
  if (
    !online ||
    !supported ||
    me.error ||
    !me.data?.host_owner ||
    workspace !== skill.workspace_id ||
    workspace !== agent.workspace_id ||
    !skill.current ||
    skill.proposed
  )
    return null;
  return (
    <>
      <Button size="sm" kind="ghost" onClick={() => show(true)}>
        {skill.state === "off"
          ? t("Skill copies for {name}", { name: agentName(agent, { always: true }) })
          : t("Skill copies")}
      </Button>
      {open && <Review key={skill.current.id} agent={agent} skill={skill} close={() => show(false)} />}
    </>
  );
}

function Review({ agent, skill, close }: Props & { close: () => void }) {
  const target = { agent_id: agent.id, skill_id: skill.id };
  const check = useOp("skills.folders", target, { topics: ["agents", "skills", "skill_versions"] });
  const reload = () => void check.refetch();
  const save = useAction("skills.set_folders", { quiet: true });
  const copy = check.data;
  const busy = check.isFetching || save.isPending;
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !save.isPending && close()}
      title={t("Skill copies for {name}", { name: agentName(agent, { always: true }) })}
      about={t(
        "Codex and Claude Code can ask Chausar for these steps. Chausar checks access each time. Other AI uses the saved skill directly.",
      )}
    >
      {check.error ? (
        <ErrorNote error={check.error} onRetry={reload} />
      ) : !copy ? (
        <Waiting />
      ) : copy.version_id !== skill.current?.id ? (
        <p role="status">{t("This skill changed. Close and review its latest version first.")}</p>
      ) : (
        <div className="space-y-3">
          <p role="status">
            {!copy.enabled
              ? copy.receipt
                ? t("This skill is off. Saved copies cannot be used.")
                : t("This skill is off. No copies are saved for this agent.")
              : copy.intact
                ? t("Both copies match the approved steps.")
                : copy.receipt
                  ? t(
                      "A copy changed or is missing. Chausar uses the saved skill until you repair the copies.",
                    )
                  : t("No local copies. This agent can still use the saved skill.")}
          </p>
          <p className="text-sm text-fg2">
            {t("Only this text is copied. No extra files or permissions are included.")}
          </p>
          <pre className="max-h-60 overflow-auto rounded-md bg-inner p-3 text-sm whitespace-pre-wrap wrap-anywhere">
            {copy.text}
          </pre>
          {copy.receipt && (
            <details className="text-sm text-fg2 wrap-anywhere">
              <summary>{t("Copy receipt")}</summary>
              <p>{copy.receipt}</p>
              <p>{t("Text fingerprint · {hash}", { hash: copy.sha256 })}</p>
            </details>
          )}
          {copy.receipt && (
            <p className="text-sm text-fg2">
              {t("Removing copies keeps the skill and its access. Changed files are left alone.")}
            </p>
          )}
          {save.error && <ErrorNote error={save.error} />}
          <div className="flex flex-wrap gap-2">
            {copy.enabled && !copy.intact && (
              <Button
                disabled={busy}
                onClick={() =>
                  save.mutate({ target, review: copy.review, install: true }, { onSettled: reload })
                }
              >
                {copy.receipt ? t("Repair copies") : t("Install copies")}
              </Button>
            )}
            {copy.receipt && (
              <Button
                kind="ghost"
                disabled={busy}
                onClick={() =>
                  save.mutate({ target, review: copy.review, install: false }, { onSettled: reload })
                }
              >
                {t("Remove copies")}
              </Button>
            )}
            <Button kind="ghost" disabled={busy} onClick={reload}>
              {t("Check again")}
            </Button>
          </div>
        </div>
      )}
    </Dialog>
  );
}

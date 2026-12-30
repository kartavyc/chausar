import { useLayoutEffect, useRef, useState } from "react";
import type { Skill } from "@/contracts";
import { asError, useCall, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, confirm, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { agentName } from "../agents/names";
import { hasSkill } from "../agents/skill-access";
import { SkillCopies } from "../agents/skill-folders";
import { useAgents } from "../agents/use-agents";
import { fileSkillOrigin, sameSkillRevision } from "./skill-pack";

export function localSkill(s: Skill) {
  return (
    s.origin === fileSkillOrigin || s.origin === "owner" || /^(agent|workflow|skill-teaching):/.test(s.origin)
  );
}

export function librarySkills(skills: Skill[], ws: string, words: string[]) {
  return skills.filter((s) => {
    if (s.workspace_id !== ws || !localSkill(s)) return false;
    if (!words.length) return true;
    const hay = [
      s.name,
      s.description,
      s.proposed?.description,
      ...(s.current?.files ?? []).map((f) => f.path),
      ...(s.proposed?.files ?? []).map((f) => f.path),
    ]
      .join(" ")
      .toLowerCase();
    return words.every((word) => hay.includes(word));
  });
}

// Changes apply to one saved ID. Never remove a managed package's part
// independently, or enable a proposal while the owner is reading it.
export function SkillControls({ s, close, refresh }: { s: Skill; close: () => void; refresh: () => void }) {
  const owner = useOwner();
  const workspace = useWorkspace();
  const call = useCall();
  const maySwitch = useHas("skills.switch");
  const mayRemove = useHas("skills.remove") && localSkill(s);
  const { team, query } = useAgents();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const scope = useRef<symbol | undefined>(undefined);
  useLayoutEffect(() => {
    scope.current = owner ? Symbol() : undefined;
    return () => {
      scope.current = undefined;
    };
  }, [call, owner]);
  if (
    !owner ||
    workspace.id !== s.workspace_id ||
    !s.current ||
    s.proposed ||
    (!localSkill(s) &&
      !s.origin.startsWith("market:skill/") &&
      !s.origin.startsWith("playbook:market:skill/"))
  )
    return null;
  const enabled = s.state === "active";
  const action = enabled ? t("Turn off skill") : t("Turn on skill");
  const assigned = team.filter((a) => hasSkill(a, { ...s, state: "active" }));
  const names = assigned.map((a) => agentName(a, { always: true }));
  const access = names.length ? t("Agents with access · {names}", { names: names.join(", ") }) : "";
  async function change(remove: boolean) {
    const ticket = scope.current;
    if (!ticket || busy) return;
    const yes = await confirm({
      title: remove ? t("Remove {title}?", { title: s.name }) : action + " · " + s.name,
      about: remove
        ? t("Deletes every version and supporting file from this workspace and removes agent access.")
        : enabled
          ? t("Agents lose access until you turn this skill back on. All versions stay saved.")
          : [t("This restores the current version for agents with access."), access]
              .filter(Boolean)
              .join(" "),
      action: remove ? t("Remove") : action,
      danger: remove,
    });
    if (!yes || ticket !== scope.current) return;
    setBusy(true);
    setError(undefined);
    try {
      const latest = await call("skills.get", { id: s.id });
      if (ticket !== scope.current) return;
      if (!sameSkillRevision(s, latest)) {
        toast(t("This skill changed. Close and review its latest version first."));
        refresh();
        return;
      }
      if (remove) {
        await call("skills.remove", { id: s.id });
        if (ticket === scope.current) close();
      } else {
        await call("skills.switch", { id: s.id, on: !enabled });
        if (ticket === scope.current) refresh();
      }
    } catch (e) {
      if (ticket === scope.current) setError(asError(e));
    } finally {
      if (ticket === scope.current) setBusy(false);
    }
  }
  return (
    <div className="space-y-2">
      {s.flag && <p className="text-sm text-fg2">{said(s.flag)}</p>}
      {!enabled && <p role="status">{t("Skill turned off. Its files and versions are still saved.")}</p>}
      <div className="flex flex-wrap gap-2">
        {maySwitch && (
          <Button
            size="sm"
            disabled={busy || (!enabled && (!query.data || !!query.error))}
            onClick={() => void change(false)}
          >
            {action}
          </Button>
        )}
        {!enabled && !query.error && assigned.map((a) => <SkillCopies key={a.id} agent={a} skill={s} />)}
        {mayRemove && (
          <Button size="sm" kind="ghost" disabled={busy} onClick={() => void change(true)}>
            {t("Remove skill")}
          </Button>
        )}
      </div>
      {!enabled && query.error && <ErrorNote error={query.error} onRetry={() => void query.refetch()} />}
      {error && <ErrorNote error={error} />}
    </div>
  );
}

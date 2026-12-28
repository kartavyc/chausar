import { useLayoutEffect, useRef, useState } from "react";
import type { Skill } from "@/contracts";
import { asError, useCall, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { agentName } from "../agents/names";
import { hasSkill } from "../agents/skill-access";
import { SkillWindow } from "../agents/skills";
import { useAgents } from "../agents/use-agents";
import { previous } from "../connections/plugin-folder";
import { installRepositorySelection, type RepositoryReview } from "./repository-plugin";
import { RepositoryToolResult, RepositoryTools } from "./repository-tool-review";
import type { ToolResult } from "./repository-tools";
import { safeName, type ImportPlan } from "./skill-file";
import {
  compareFiles,
  Current,
  ImageReview,
  needsImageReview,
  needsScriptReview,
  Plain,
  SharedFiles,
  SupportingChanges,
} from "./skill-revision";
import { ScriptReview } from "./skill-resources";
import {
  packSaveInput,
  packTarget,
  sameSkillRevision,
  savePack,
  type PackEntry,
  type PackResult,
  type PackWrite,
} from "./skill-pack";

type PackProps = {
  entries: PackEntry[];
  authorized: boolean;
  close: () => void;
  reset: () => void;
  repository?: RepositoryReview;
};

const folderLabel = (folder: string) => (folder === "." ? t("Repository root") : folder);

export function PackReview(props: PackProps) {
  const list = useOp("skills.list", {}, { topics: ["skills", "skill_versions"] });
  if (list.data)
    return <Review {...props} skills={list.data} error={list.error} refresh={() => void list.refetch()} />;
  return (
    <Dialog
      open
      title={props.repository ? t("Review repository plugin") : t("Review skill pack")}
      onOpenChange={(o) => !o && props.close()}
    >
      {list.error ? <ErrorNote error={list.error} onRetry={() => void list.refetch()} /> : <Waiting />}
    </Dialog>
  );
}

type Choice = { images: boolean; scripts: boolean; name: string; selected: boolean; removed: boolean };
const initial = (name: string): Choice => ({
  name,
  selected: false,
  removed: false,
  images: false,
  scripts: false,
});

function Review({
  entries,
  authorized,
  close,
  reset,
  skills,
  error,
  refresh,
  repository,
}: PackProps & { skills: Skill[]; error: ReturnType<typeof asError> | null; refresh: () => void }) {
  const ws = useWorkspace();
  const call = useCall();
  const { team, query } = useAgents();
  const live = new Map(skills.filter((s) => s.workspace_id === ws.id).map((s) => [s.name, s]));
  const [reviewed] = useState(live);
  const [choices, setChoices] = useState(new Map<string, Choice>());
  const [tools, setTools] = useState(new Set<string>());
  const [results, setResults] = useState<{ skills: PackResult[]; tools: ToolResult[] }>();
  const servers = useOp("mcp.list", {}, { enabled: !!repository?.tools.length, topics: ["mcp_servers"] });
  const [busy, setBusy] = useState(false);
  const [opened, open] = useState<string | null>(null);
  const lock = useRef(false);
  // In-flight writes are left to settle. Changing scope or losing owner access stops further writes.
  const scope = useRef<symbol | undefined>(undefined);
  useLayoutEffect(() => {
    scope.current = authorized ? Symbol() : undefined;
    return () => {
      scope.current = undefined;
    };
  }, [authorized, call]);

  const rows = entries.map((entry) => {
    if ("error" in entry) return entry;
    const choice = choices.get(entry.folder) ?? initial(entry.plan.name);
    const name = safeName(choice.name);
    const target = packTarget(name, entry.plan, reviewed.get(name), live.get(name));
    return {
      ...entry,
      name,
      target: repository && target.kind === "update" ? ({ kind: "collision" } as const) : target,
      choice,
    };
  });
  const selected = rows.flatMap((row) => ("choice" in row && row.choice.selected ? [row] : []));
  const selectedTools = (repository?.tools ?? []).filter(
    (plan) => tools.has(plan.url) && (!servers.data || !previous(servers.data, plan)),
  );
  const names = new Set(selected.map((row) => row.name));
  const duplicates = names.size !== selected.length;
  const ready =
    authorized &&
    (!selected.length || (!error && !!query.data && !query.error)) &&
    (!selectedTools.length || (!!servers.data && !servers.error)) &&
    selected.length + selectedTools.length > 0 &&
    !duplicates &&
    selected.every(({ name, target, plan, choice }) => {
      if (!name || (target.kind !== "install" && target.kind !== "update")) return false;
      const changes = compareFiles(target.kind === "update" ? target.skill.current : undefined, plan);
      return (
        (choice.removed || !changes.some((f) => f.next === undefined)) &&
        (choice.images || !needsImageReview(changes)) &&
        (choice.scripts || !needsScriptReview(changes))
      );
    });

  async function apply() {
    const pendingScope = scope.current;
    if (!ready || !pendingScope || lock.current || results) return;
    const writes: PackWrite[] = [];
    for (const { folder, name, plan, target } of selected) {
      if (target.kind !== "install" && target.kind !== "update") return;
      writes.push({ folder, name, input: packSaveInput(name, plan, target) });
    }
    lock.current = true;
    setBusy(true);
    try {
      const canContinue = () => scope.current === pendingScope;
      setResults(
        repository
          ? await installRepositorySelection(
              { skills: writes, tools: selectedTools },
              ws.id,
              (input) => call("skills.save", input),
              (input) => call("mcp.add", input),
              canContinue,
            )
          : { skills: await savePack(writes, (input) => call("skills.save", input), canContinue), tools: [] },
      );
      refresh();
      if (selectedTools.length) void servers.refetch();
    } finally {
      lock.current = false;
      setBusy(false);
    }
  }

  if (opened) return <SkillWindow id={opened} onClose={() => open(null)} />;

  return (
    <Dialog
      open
      width="lg"
      title={
        repository
          ? results
            ? t("Repository installation results")
            : t("Review repository plugin")
          : results
            ? t("Skill pack results")
            : t("Review skill pack")
      }
      onOpenChange={(o) => !o && !lock.current && close()}
      actions={
        <>
          <Button kind="ghost" disabled={busy} onClick={reset}>
            {repository ? t("Back to repository") : t("Back to skill folders")}
          </Button>
          {results ? (
            <Button kind="primary" onClick={close}>
              {t("Done")}
            </Button>
          ) : (
            <Button kind="primary" busy={busy} disabled={!ready} onClick={() => void apply()}>
              {repository ? t("Install selected parts") : t("Apply selected skills")}
            </Button>
          )}
        </>
      }
    >
      {repository && (
        <div className="mb-4 space-y-1 rounded-lg bg-wash p-3 text-sm">
          <p className="font-medium">{t("Workspace · {name}", { name: ws.name })}</p>
          <p className="break-all" dir="ltr">
            {repository.repository}
          </p>
          <p className="break-all">{t("Commit · {revision}", { revision: repository.revision })}</p>
          <p className="break-all">
            {t("Folder · {folder}", { folder: repository.folder || t("Repository root") })}
          </p>
        </div>
      )}
      {results ? (
        <div className="space-y-2">
          <p role="status">
            {t(
              repository
                ? "Saved {count} of {total} selected parts."
                : "Saved {count} of {total} selected skills.",
              {
                count: [...results.skills, ...results.tools].filter((r) => r.kind === "saved").length,
                total: results.skills.length + results.tools.length,
              },
            )}
          </p>
          <ul className="divide-y divide-line">
            {results.skills.map((result) => (
              <ResultRow
                key={result.folder}
                result={result}
                authorized={authorized}
                open={open}
                currentScope={() => {
                  const current = scope.current;
                  return () => current !== undefined && scope.current === current;
                }}
              />
            ))}
            {results.tools.map((result) => (
              <RepositoryToolResult
                key={result.plan.url}
                result={result}
                open={(id) => {
                  close();
                  openPanel("mcp", id);
                }}
              />
            ))}
          </ul>
        </div>
      ) : (
        <div className="space-y-4">
          {repository && (
            <div className="space-y-1 text-sm">
              <p>
                {t("Choose the parts to install. Web tools are saved without starting them or signing in.")}
              </p>
              <p>{t("Local programs, hooks and credentials are left out.")}</p>
              {!!repository.omitted && (
                <p>
                  {t("Skipped files or unsupported definitions · {count}", { count: repository.omitted })}
                </p>
              )}
              {!rows.length && !repository.tools.length && (
                <p role="status">
                  {t("No supported skills or web tools in this folder. Choose another revision or folder.")}
                </p>
              )}
            </div>
          )}
          {!!rows.length && (
            <div className="space-y-1 rounded-lg bg-wash p-3 text-sm">
              <p>
                {t(
                  repository
                    ? "Open each skill to review its instructions before selecting it."
                    : "Open each skill to review its instructions and choose whether to install or update it.",
                )}
              </p>
              <p>
                {t("Everyone in {workspace} can read these files after installation.", {
                  workspace: ws.name,
                })}
              </p>
              <p>{t("New skills are available to current and future agents with default skill access.")}</p>
              <p>{t("Agents use their existing tools and accounts to follow these instructions.")}</p>
            </div>
          )}
          <ul className="divide-y divide-line">
            {rows.map((row) => {
              if ("error" in row)
                return (
                  <li key={row.folder} className="py-3">
                    <p className="font-medium wrap-anywhere">{folderLabel(row.folder)}</p>
                    <p className="text-sm text-fail">{row.error}</p>
                  </li>
                );
              const current = row.target.kind === "update" ? row.target.skill : undefined;
              const names = team
                .filter((a) => (current ? hasSkill(a, current) : !a.skills?.length))
                .map((a) => agentName(a, { always: true }));
              return (
                <li key={row.folder} className="py-3">
                  <PackRow
                    {...row}
                    agents={names}
                    disabled={busy || !authorized}
                    change={(choice) => setChoices((previous) => new Map(previous).set(row.folder, choice))}
                  />
                </li>
              );
            })}
          </ul>
          {(!repository || !!rows.length) && (
            <p role="status">{t("Selected skills · {count}", { count: selected.length })}</p>
          )}
          {!!repository?.tools.length && (
            <>
              <RepositoryTools
                tools={repository.tools}
                servers={servers.data}
                selected={tools}
                disabled={busy || !authorized || !!servers.error}
                choose={(url, on) =>
                  setTools((old) => {
                    const next = new Set(old);
                    if (on) next.add(url);
                    else next.delete(url);
                    return next;
                  })
                }
              />
              <p role="status">{t("Selected web tools · {count}", { count: selectedTools.length })}</p>
              {servers.error && <ErrorNote error={servers.error} onRetry={() => void servers.refetch()} />}
            </>
          )}
          {duplicates && (
            <p role="alert" className="text-fail">
              {t("Each selected skill needs a different name.")}
            </p>
          )}
          {error ? (
            <ErrorNote error={error} />
          ) : query.error ? (
            <ErrorNote error={query.error} />
          ) : (
            !query.data && <Waiting />
          )}
        </div>
      )}
    </Dialog>
  );
}

function PackRow({
  folder,
  plan,
  name,
  target,
  choice,
  agents,
  disabled,
  change,
}: {
  folder: string;
  plan: ImportPlan;
  name: string;
  target: ReturnType<typeof packTarget>;
  choice: Choice;
  agents: string[];
  disabled: boolean;
  change: (choice: Choice) => void;
}) {
  const [expanded, expand] = useState(false);
  const current = target.kind === "update" ? target.skill.current : undefined;
  const changes = expanded ? compareFiles(current, plan) : [];
  const removes = changes.some((row) => row.next === undefined);
  return (
    <details onToggle={(e) => expand(e.currentTarget.open)}>
      <summary className="cursor-pointer font-medium wrap-anywhere">
        {folderLabel(folder)}
        <span className="ms-2 text-sm text-fg2">
          ·{" "}
          {choice.selected
            ? t("Selected")
            : current
              ? t("Update available")
              : target.kind === "install"
                ? t("New skill")
                : t("Review required")}
        </span>
      </summary>
      {expanded && (
        <div className="mt-3 space-y-4">
          <Field label={t("Skill name")}>
            <Input
              maxLength={96}
              disabled={disabled}
              value={choice.name}
              onChange={(e) => change(initial(e.target.value))}
            />
          </Field>
          {!name && <p className="text-fail">{t("Use a name with letters or numbers.")}</p>}
          {target.kind === "collision" && (
            <p className="text-fail">
              {t("That name is already in use. Choose another name to keep both skills.")}
            </p>
          )}
          {target.kind === "stale" && (
            <p role="alert" className="text-fail">
              {t("This skill changed during review. Start a new review or choose a new name.")}
            </p>
          )}
          {current && (
            <p className="text-sm text-fg2">
              {t("Updates use the skill’s current agent access. You can restore an earlier version.")}
            </p>
          )}
          {!!agents.length && (
            <p className="text-sm text-fg2 wrap-anywhere">
              {t(current ? "Can use the new version · {names}" : "Default access now · {names}", {
                names: agents.join(", "),
              })}
            </p>
          )}
          <div className="grid gap-3 sm:grid-cols-2">
            {current && (
              <div className="min-w-0">
                <Current version={current} />
              </div>
            )}
            <div className={current ? "min-w-0" : "min-w-0 sm:col-span-2"}>
              <p className="mb-1 font-medium">
                {current ? t("Replacement instructions") : t("Instructions to install")}
              </p>
              <Plain text={plan.instructions(name || "skill")} />
            </div>
          </div>
          <SharedFiles plan={plan} />
          <SupportingChanges rows={changes} version={current?.version} />
          {needsImageReview(changes) && (
            <ImageReview
              checked={choice.images}
              disabled={disabled}
              onChange={(images) => change({ ...choice, images, selected: choice.selected && images })}
            />
          )}
          {needsScriptReview(changes) && (
            <ScriptReview
              checked={choice.scripts}
              disabled={disabled}
              onChange={(scripts) => change({ ...choice, scripts, selected: choice.selected && scripts })}
            />
          )}
          {removes && (
            <Checkbox
              label={t("Leave out the files marked as removed in this version.")}
              checked={choice.removed}
              disabled={disabled}
              onChange={(removed) => change({ ...choice, removed, selected: choice.selected && removed })}
            />
          )}
          <div>
            <Checkbox
              label={t(current ? "Update {name} to a new version" : "Install and enable {name}", { name })}
              checked={choice.selected}
              disabled={
                disabled ||
                !name ||
                (!choice.selected &&
                  (target.kind === "collision" ||
                    target.kind === "stale" ||
                    (removes && !choice.removed) ||
                    (needsImageReview(changes) && !choice.images) ||
                    (needsScriptReview(changes) && !choice.scripts)))
              }
              onChange={(selected) => change({ ...choice, selected })}
            />
          </div>
        </div>
      )}
    </details>
  );
}

function ResultRow({
  result,
  authorized,
  open,
  currentScope,
}: {
  result: PackResult;
  authorized: boolean;
  open: (id: string) => void;
  currentScope: () => () => boolean;
}) {
  const call = useCall();
  const canSwitch = useHas("skills.switch");
  const lock = useRef(false);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<"off" | "changed" | "uncertain">();

  async function turnOff(skill: Skill) {
    if (lock.current || !authorized || !canSwitch || status) return;
    lock.current = true;
    setBusy(true);
    const mayContinue = currentScope();
    try {
      const latest = await call("skills.get", { id: skill.id });
      if (!mayContinue()) return;
      if (!sameSkillRevision(skill, latest)) {
        setStatus("changed");
        return;
      }
      const disabled = await call("skills.switch", { id: skill.id, on: false });
      setStatus(disabled.id === skill.id && disabled.state === "off" ? "off" : "uncertain");
    } catch {
      setStatus("uncertain");
    } finally {
      lock.current = false;
      setBusy(false);
    }
  }

  return (
    <li className="space-y-1.5 py-3">
      <p className="font-medium wrap-anywhere">
        {result.name} · {folderLabel(result.folder)}
      </p>
      {result.kind === "saved" && (
        <>
          {status !== "off" && (
            <p className="text-sm text-fg2">
              {result.input.id
                ? t("Updated to version {n}", { n: result.skill.current.version })
                : t("Installed and enabled")}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button size="sm" disabled={!authorized || busy} onClick={() => open(result.skill.id)}>
              {result.input.id ? t("Review version history") : t("Open installed skill")}
            </Button>
            {!result.input.id && canSwitch && !status && (
              <Button size="sm" disabled={!authorized} busy={busy} onClick={() => void turnOff(result.skill)}>
                {t("Turn off {name}", { name: result.name })}
              </Button>
            )}
          </div>
          {status === "off" && (
            <p role="status">{t("Skill turned off. Its files and versions are still saved.")}</p>
          )}
          {status === "changed" && (
            <p role="alert">{t("This skill changed. Close and review its latest version first.")}</p>
          )}
          {status === "uncertain" && (
            <p role="alert">{t("Could not confirm the skill was turned off. Check Installed.")}</p>
          )}
        </>
      )}
      {result.kind === "failed" && <ErrorNote error={result.error} />}
      {result.kind === "uncertain" && (
        <p role="alert">{t("Save unconfirmed. Check Installed before trying again.")}</p>
      )}
      {result.kind === "skipped" && (
        <p className="text-sm text-fg2">{t("Skipped because the batch stopped.")}</p>
      )}
    </li>
  );
}

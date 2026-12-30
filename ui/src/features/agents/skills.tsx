/**
 * Skills that agents propose wait for the owner: a new one, or a newer version of one in use. Here
 * the owner reads what it is for, its steps as they are, what changed against the version in use,
 * why it was proposed and from which work, and accepts it, rewords it first, or turns it down.
 * A yes is for the version that was read: if it changed meanwhile the engine refuses (`conflict`)
 * and the new text is shown, never accepted by itself. Older versions can be gone back to.
 */
import { useQueryClient } from "@tanstack/react-query";
import { BookOpen } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Skill, SkillVersion } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Dialog,
  ErrorNote,
  Field,
  Input,
  List,
  Markdown,
  Row,
  StateLabel,
  Textarea,
  Time,
  type StateWords,
  Waiting,
  cx,
  toast,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { go, useQueryValue } from "@/shell/router";
import { useOwner } from "@/shell/role";
import { SkillControls } from "../market/local-skills";
import { VersionFiles } from "../market/skill-resources";
import { agentName } from "./names";
import { useAgents } from "./use-agents";
import { activeSkill, hasSkill, SkillAccess } from "./skill-access";

/** The author is the actor on the proposal, independent of the skill's origin. */
function useProposalWords() {
  const { byId } = useAgents();
  const owner = useOwner();
  return (p: SkillVersion, current: Skill["current"], detail = false) => {
    const [kind, id] = p.by.split(":");
    const n = p.version;
    if (kind === "owner" && owner) {
      if (!current) return detail ? t("You proposed a new skill.") : t("You proposed a new skill");
      return detail
        ? t("You proposed version {n} instead of version {m}.", { n, m: current.version })
        : t("You proposed version {n}", { n });
    }
    const who =
      kind === "owner"
        ? t("Workspace owner")
        : kind === "agent"
          ? agentName(byId.get(id ?? ""), { always: true })
          : kind === "workflow"
            ? t("A workflow")
            : t("Someone on another device");
    if (!current)
      return detail ? t("{who} proposes a new skill.", { who }) : t("{who} proposes a new skill", { who });
    return detail
      ? t("{who} proposes version {n} instead of version {m}.", { who, n, m: current.version })
      : t("{who} proposes version {n}", { who, n });
  };
}

/** Lines kept, added and taken out, from one text to the next. */
export function lineDiff(from: string, to: string): { kind: "same" | "added" | "removed"; text: string }[] {
  const a = from.split("\n");
  const b = to.split("\n");
  // Avoid allocating a quadratic matrix for long, line-heavy imported instructions.
  if (a.length * b.length > 1_000_000) {
    if (from === to) return [{ kind: "same", text: from }];
    return [
      { kind: "removed", text: from },
      { kind: "added", text: to },
    ];
  }
  // The longest run the two share, from the end, so the walk below goes forward.
  const lcs = Array.from({ length: a.length + 1 }, () => Array.from({ length: b.length + 1 }, () => 0));
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      lcs[i]![j] = a[i] === b[j] ? lcs[i + 1]![j + 1]! + 1 : Math.max(lcs[i + 1]![j]!, lcs[i]![j + 1]!);
  const out: { kind: "same" | "added" | "removed"; text: string }[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      out.push({ kind: "same", text: a[i]! });
      i++;
      j++;
    } else if (lcs[i + 1]![j]! >= lcs[i]![j + 1]!) out.push({ kind: "removed", text: a[i++]! });
    else out.push({ kind: "added", text: b[j++]! });
  }
  while (i < a.length) out.push({ kind: "removed", text: a[i++]! });
  while (j < b.length) out.push({ kind: "added", text: b[j++]! });
  return out;
}

/** Members can read proposals. Only the owner can decide. */
export function SkillProposals({ by, className }: { by?: string; className?: string }) {
  const owner = useOwner();
  const list = useOp("skills.list", {}, { topics: ["skills", "skill_versions"] });
  const [open, setOpen] = useState<string | null>(null);
  const words = useProposalWords();
  const waiting = (list.data ?? []).filter((s) => s.proposed && (!by || s.proposed.by === `agent:${by}`));
  // Home can remove its whole queue when the last proposal is accepted. The
  // notice can reopen the exact skill from the agent's persistent Skills section.
  const [requested, setRequested] = useQueryValue("reviewSkill");
  const review =
    by &&
    owner &&
    requested &&
    !list.error &&
    list.data?.find((s) => s.id === requested && activeSkill(s) && !s.proposed);
  if (review)
    return (
      <Dialog open title={review.name} width="lg" onOpenChange={(o) => !o && setRequested(null)}>
        <SkillAccess skill={review} />
      </Dialog>
    );
  return (
    <>
      {waiting.length > 0 && (
        <section aria-label={t("Skills waiting for you")} className={className}>
          <List>
            {waiting.map((s) => (
              <Row
                key={s.id}
                lead={<BookOpen size={18} className="text-mute" aria-hidden />}
                title={s.name}
                sub={words(s.proposed!, s.current)}
                meta={<StateLabel state="needs_you" />}
                onOpen={() => setOpen(s.id)}
                actions={
                  owner === false ? (
                    <span className="text-sm text-mute">{t("Only the owner can accept it.")}</span>
                  ) : (
                    <Button size="sm" onClick={() => setOpen(s.id)}>
                      {t("Read and decide")}
                    </Button>
                  )
                }
                showActions
              />
            ))}
          </List>
        </section>
      )}
      {open && <SkillWindow id={open} onClose={() => setOpen(null)} />}
    </>
  );
}

/** One skill: the proposal waiting, the version in use, and the ones before. */
export function SkillWindow({
  id,
  onClose,
  teachingChat,
  returnTo,
}: {
  id: string | null;
  onClose: () => void;
  teachingChat?: string;
  returnTo?: React.RefObject<HTMLElement | null>;
}) {
  const skill = useOp(
    "skills.get",
    { id: id ?? "" },
    { enabled: Boolean(id), topics: ["skills", "skill_versions"] },
  );
  const mismatch =
    teachingChat &&
    (skill.data?.id !== id ||
      skill.data?.origin !== `skill-teaching:${teachingChat}` ||
      (skill.data?.proposed && skill.data.proposed.version !== 1));
  return (
    <Dialog
      open={Boolean(id)}
      returnTo={returnTo}
      onOpenChange={(o) => !o && onClose()}
      title={mismatch ? t("Skill") : (skill.data?.name ?? t("Skill"))}
      width="lg"
    >
      {skill.error ? (
        <ErrorNote error={skill.error} onRetry={() => void skill.refetch()} />
      ) : skill.data && mismatch ? (
        <p role="alert">{t("This teaching session has ended.")}</p>
      ) : skill.data ? (
        <SkillBody key={skill.data.id} s={skill.data} onDone={onClose} again={() => void skill.refetch()} />
      ) : (
        <Waiting />
      )}
    </Dialog>
  );
}

function SkillBody({ s, onDone, again }: { s: Skill; onDone: () => void; again: () => void }) {
  const owner = useOwner() === true;
  const p = s.proposed;
  // The version the owner read. It stays while a newer one arrives, so the change is said.
  const [read, setRead] = useState(p?.version ?? 0);
  // A cached proposal can disappear after another window accepts it. Only
  // open the access step for a decision made here and for that exact version.
  const [accepted, setAccepted] = useState<string>();
  const review = owner && !!accepted && !p && activeSkill(s) && s.current?.id === accepted;
  const access = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (review) access.current?.focus();
  }, [review]);
  if (review)
    return (
      <div ref={access} tabIndex={-1} className="space-y-4 outline-none">
        <SkillAccess skill={s} />
        <Button onClick={onDone}>{t("Done")}</Button>
      </div>
    );
  return (
    <div className="flex flex-col gap-6">
      {p ? (
        <Proposal
          key={p.version}
          s={s}
          p={p}
          owner={owner}
          onDone={onDone}
          read={read}
          setRead={setRead}
          reviewAccess={setAccepted}
          again={again}
        />
      ) : s.current ? (
        <div>
          <p className="mb-1 text-sm text-mute">{t("What it is for")}</p>
          <p>{s.current.description}</p>
          <p className="mb-1 mt-4 text-sm text-mute">
            {t("Its steps, version {n}", { n: s.current.version })}
          </p>
          <div className="rounded-md bg-inner px-3 py-2.5">
            <Markdown text={s.current.body} />
          </div>
          <VersionFiles version={s.current} />
        </div>
      ) : (
        <p className="text-mute">{t("No version of it is in use.")}</p>
      )}
      {activeSkill(s) && !p && <SkillAccess skill={s} />}
      <Versions s={s} owner={owner} />
      {owner && <SkillControls s={s} close={onDone} refresh={again} />}
    </div>
  );
}

// The owner can reopen a skill before the next change event. Refresh its
// description and history together, including an unfinished first read.
function useRefreshSkill() {
  const cache = useQueryClient();
  return ({ id, workspace_id }: Skill) => {
    void cache.invalidateQueries({ queryKey: ["skills.list", workspace_id] });
    for (const op of ["skills.get", "skills.versions"]) {
      const queryKey = [op, workspace_id, { id }];
      void cache.cancelQueries({ queryKey });
      void cache.invalidateQueries({ queryKey });
    }
  };
}

function Proposal({
  s,
  p,
  owner,
  onDone,
  read,
  setRead,
  reviewAccess,
  again,
}: {
  s: Skill;
  p: SkillVersion;
  owner: boolean;
  onDone: () => void;
  read: number;
  setRead: (n: number) => void;
  reviewAccess: (version: string) => void;
  again: () => void;
}) {
  const words = useProposalWords();
  const [rewording, setRewording] = useState(false);
  const [description, setDescription] = useState(p.description);
  const [body, setBody] = useState(p.body);
  const [why, setWhy] = useState("");
  const [saying, setSaying] = useState(false);
  const changed = read !== p.version;
  const { team, query } = useAgents();
  const refresh = useRefreshSkill();
  const active = team.filter((a) => a.workspace_id === s.workspace_id && a.state === "active");
  const available = (skill: Skill) => !query.error && active.some((a) => hasSkill(a, skill));
  const accept = useAction("skills.accept", {
    quiet: true,
    onSuccess: (saved) => {
      refresh(saved);
      if (available(saved)) {
        toast(t("Accepted. Agents with access can use this version now."));
        onDone();
        return;
      }
      if (saved.current) reviewAccess(saved.current.id);
      const agent =
        active.find((a) => a.lead) ?? active[0] ?? team.find((a) => a.workspace_id === saved.workspace_id);
      toast({
        title: t("Accepted. Review who can use this skill."),
        stay: true,
        action: agent && {
          label: t("Review access"),
          run: () =>
            go(`/agents/${encodeURIComponent(agent.id)}?tab=may&reviewSkill=${encodeURIComponent(saved.id)}`),
        },
      });
    },
  });
  const reject = useAction("skills.reject", {
    onSuccess: () => {
      toast(t("Turned down"));
      onDone();
    },
  });
  const edited = rewording && (body !== p.body || description !== p.description);
  const yes = () =>
    accept.mutate(
      { id: s.id, version: read, ...(edited && { body, description }) },
      // Someone changed it meanwhile: fetch the new text, and say so before anything else.
      { onError: (e) => void (e.code === "conflict" && again()) },
    );
  const conflict = accept.error?.code === "conflict";
  if (accept.isSuccess) return <Waiting />;
  return (
    <div className="flex flex-col gap-4">
      {(changed || conflict) && (
        <div role="alert" className="rounded-md bg-wait-soft px-3 py-2.5">
          <p className="font-medium">{t("It changed after you read it.")}</p>
          <p className="text-sm text-fg2">
            {changed
              ? t("Below is version {n}, as it is now. Read it before you accept it.", { n: p.version })
              : t("Nothing was accepted. Read the new text below.")}
          </p>
          {changed && (
            <Button size="sm" className="mt-2" onClick={() => setRead(p.version)}>
              {t("I have read version {n}", { n: p.version })}
            </Button>
          )}
        </div>
      )}
      <p className="text-sm text-mute">
        {words(p, s.current, true)} <Time at={p.created_at} />
      </p>
      {p.why && (
        <div>
          <p className="mb-1 text-sm text-mute">{t("Why")}</p>
          <p className="whitespace-pre-wrap">{p.why}</p>
        </div>
      )}
      {p.runs.length > 0 && (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
          <span className="text-mute">
            {tn(p.runs.length, "From this work", "From this work, {n} times")}
          </span>
          {p.runs.map((r, i) => (
            <button
              key={r}
              type="button"
              className="underline decoration-line-strong underline-offset-2 hover:text-fg"
              onClick={() => openPanel("run", r)}
            >
              {p.runs.length > 1 ? t("Work {n}", { n: i + 1 }) : t("Open the work")}
            </button>
          ))}
        </div>
      )}
      {rewording ? (
        <div className="flex flex-col gap-3">
          <Field label={t("What it is for")}>
            <Input value={description} onChange={(e) => setDescription(e.target.value)} />
          </Field>
          <Field label={t("Its steps")}>
            <Textarea
              rows={12}
              className="font-mono text-sm"
              value={body}
              onChange={(e) => setBody(e.target.value)}
            />
          </Field>
        </div>
      ) : (
        <>
          <div>
            <p className="mb-1 text-sm text-mute">{t("What it is for")}</p>
            <p>{p.description}</p>
            {s.current && s.current.description !== p.description && (
              <p className="mt-1 text-sm text-mute line-through">{s.current.description}</p>
            )}
          </div>
          {s.current ? (
            <div>
              <p className="mb-1 text-sm text-mute">
                {t("What changed against version {n}", { n: s.current.version })}
              </p>
              <Diff from={s.current.body} to={p.body} />
            </div>
          ) : (
            <div>
              <p className="mb-1 text-sm text-mute">{t("Its steps")}</p>
              <div className="rounded-md bg-inner px-3 py-2.5">
                <Markdown text={p.body} />
              </div>
            </div>
          )}
        </>
      )}
      <VersionFiles version={p} />
      {owner ? (
        <>
          {query.data && !query.error && !available({ ...s, state: "active", current: p }) && (
            <p className="text-sm text-fg2">
              {t("After accepting, choose which agents can use this skill.")}
            </p>
          )}
          {accept.error && !conflict && <ErrorNote error={accept.error} />}
          {saying ? (
            <form
              className="flex flex-wrap items-end gap-2"
              onSubmit={(e) => {
                e.preventDefault();
                reject.mutate({ id: s.id, reason: why.trim() || null });
              }}
            >
              <Field label={t("Why not (the agent reads this)")} className="min-w-60 flex-1">
                <Input autoFocus value={why} onChange={(e) => setWhy(e.target.value)} />
              </Field>
              <Button type="submit" busy={reject.isPending}>
                {t("Turn it down")}
              </Button>
              <Button kind="ghost" onClick={() => setSaying(false)}>
                {t("Cancel")}
              </Button>
            </form>
          ) : (
            <div className="flex flex-wrap gap-2">
              <Button kind="primary" busy={accept.isPending} disabled={changed} onClick={yes}>
                {edited ? t("Accept as reworded") : t("Accept")}
              </Button>
              {!rewording && <Button onClick={() => setRewording(true)}>{t("Reword it first")}</Button>}
              {rewording && (
                <Button
                  kind="ghost"
                  onClick={() => (setRewording(false), setBody(p.body), setDescription(p.description))}
                >
                  {t("Keep the words as proposed")}
                </Button>
              )}
              <Button kind="ghost" onClick={() => setSaying(true)}>
                {t("Turn down")}
              </Button>
            </div>
          )}
        </>
      ) : (
        <p className="text-sm text-mute">{t("Only the owner can accept it.")}</p>
      )}
    </div>
  );
}

/** The steps as a list of lines, what is new marked, what goes struck through. */
function Diff({ from, to }: { from: string; to: string }) {
  const lines = lineDiff(from, to);
  if (lines.every((l) => l.kind === "same"))
    return <p className="text-sm text-mute">{t("The steps are the same.")}</p>;
  return (
    <ol className="overflow-auto rounded-md bg-inner py-2 font-mono text-sm" aria-label={t("Changes")}>
      {lines.map((l, i) => (
        <li
          key={i}
          className={cx(
            "flex gap-2 whitespace-pre-wrap px-3 wrap-anywhere",
            l.kind === "added" && "bg-accent-soft",
            l.kind === "removed" && "bg-fail-soft text-fg2 line-through",
          )}
        >
          <span aria-hidden className="w-3 shrink-0 text-mute">
            {l.kind === "added" ? "+" : l.kind === "removed" ? "−" : ""}
          </span>
          <span className="sr-only">
            {l.kind === "added" ? t("Added:") : l.kind === "removed" ? t("Taken out:") : ""}
          </span>
          <span className="min-w-0">{l.text || " "}</span>
        </li>
      ))}
    </ol>
  );
}

function Versions({ s, owner }: { s: Skill; owner: boolean }) {
  // Closing a proposal can cancel its history read. Reopening the new
  // version must never reuse a list that marks the previous one as current.
  const all = useOp(
    "skills.versions",
    { id: s.id },
    { topics: ["skill_versions"], revision: s.current?.id ?? "" },
  );
  const [reading, setReading] = useState<number | null>(null);
  const refresh = useRefreshSkill();
  const back = useAction("skills.rollback", {
    onSuccess: (saved) => {
      refresh(saved);
      toast(t("Saved"));
    },
  });
  const old = (all.data ?? []).filter((v) => v.state !== "proposed");
  const canRestore = owner && (!!s.current || !s.origin.trim().startsWith("skill-teaching:"));
  if (!old.length) return null;
  const shown = old.find((v) => v.version === reading);
  return (
    <section aria-label={t("Versions")}>
      <h3 className="mb-1 font-medium">{t("Versions")}</h3>
      <List>
        {old.map((v) => (
          <Row
            key={v.id}
            title={t("Version {n}", { n: v.version })}
            sub={v.why || v.description}
            meta={<StateLabel state={v.state} words={versionWords} />}
            onOpen={() => setReading(reading === v.version ? null : v.version)}
            actions={
              canRestore && v.state !== "current" ? (
                <Button
                  size="sm"
                  busy={back.isPending}
                  onClick={() => back.mutate({ id: s.id, version: v.version })}
                >
                  {t("Go back to this one")}
                </Button>
              ) : undefined
            }
            showActions
          />
        ))}
      </List>
      {shown && (
        <div className="mt-2 rounded-md bg-inner px-3 py-2.5">
          <Markdown text={shown.body} />
          <VersionFiles version={shown} />
        </div>
      )}
    </section>
  );
}
const versionWords: StateWords = {
  current: ["done", "In use"],
  previous: ["quiet", "Used before"],
  rejected: ["quiet", "Turned down"],
  proposed: ["needs", "Waiting for you"],
};

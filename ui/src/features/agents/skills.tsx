/**
 * Skills that agents propose wait for the owner: a new one, or a newer version of one in use. Here
 * the owner reads what it is for, its steps as they are, what changed against the version in use,
 * why it was proposed and from which work, and accepts it, rewords it first, or turns it down.
 * A yes is for the version that was read: if it changed meanwhile the engine refuses (`conflict`)
 * and the new text is shown, never accepted by itself. Older versions can be gone back to.
 */
import { BookOpen } from "lucide-react";
import { useState } from "react";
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
import { useOwner } from "@/shell/role";
import { SkillControls } from "../market/local-skills";
import { VersionFiles } from "../market/skill-resources";
import { agentName } from "./names";
import { useAgents } from "./use-agents";
import { activeSkill, SkillAccess } from "./skill-access";

/** Who wrote a version, from the engine's `agent:<id>` or `owner`. */
function useBy() {
  const { byId } = useAgents();
  return (by: string) => {
    const [kind, id] = by.split(":");
    if (kind === "owner") return t("You");
    if (kind === "agent") return agentName(byId.get(id ?? ""), { always: true });
    if (kind === "workflow") return t("A workflow");
    return t("Someone on another device");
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

/** Every proposal waiting, as rows to open. Nothing when none wait or this is not the owner's device. */
export function SkillProposals({ by, className }: { by?: string; className?: string }) {
  const owner = useOwner();
  const list = useOp("skills.list", {}, { topics: ["skills", "skill_versions"] });
  const [open, setOpen] = useState<string | null>(null);
  const who = useBy();
  const waiting = (list.data ?? []).filter((s) => s.proposed && (!by || s.proposed.by === `agent:${by}`));
  if (!waiting.length) return null;
  return (
    <section aria-label={t("Skills waiting for you")} className={className}>
      <List>
        {waiting.map((s) => (
          <Row
            key={s.id}
            lead={<BookOpen size={18} className="text-mute" aria-hidden />}
            title={s.name}
            sub={
              s.current
                ? t("{who} proposes version {n}", { who: who(s.proposed!.by), n: s.proposed!.version })
                : t("{who} proposes a new skill", { who: who(s.proposed!.by) })
            }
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
      <SkillWindow id={open} onClose={() => setOpen(null)} />
    </section>
  );
}

/** One skill: the proposal waiting, the version in use, and the ones before. */
export function SkillWindow({ id, onClose }: { id: string | null; onClose: () => void }) {
  const skill = useOp(
    "skills.get",
    { id: id ?? "" },
    { enabled: Boolean(id), topics: ["skills", "skill_versions"] },
  );
  return (
    <Dialog
      open={Boolean(id)}
      onOpenChange={(o) => !o && onClose()}
      title={skill.data?.name ?? t("Skill")}
      width="lg"
    >
      {skill.error ? (
        <ErrorNote error={skill.error} />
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

function Proposal({
  s,
  p,
  owner,
  onDone,
  read,
  setRead,
  again,
}: {
  s: Skill;
  p: SkillVersion;
  owner: boolean;
  onDone: () => void;
  read: number;
  setRead: (n: number) => void;
  again: () => void;
}) {
  const who = useBy();
  const [rewording, setRewording] = useState(false);
  const [description, setDescription] = useState(p.description);
  const [body, setBody] = useState(p.body);
  const [why, setWhy] = useState("");
  const [saying, setSaying] = useState(false);
  const changed = read !== p.version;
  const accept = useAction("skills.accept", {
    quiet: true,
    onSuccess: () => {
      toast(
        s.origin.startsWith("skill-teaching:")
          ? t("Accepted. Review who can use this skill.")
          : t("Accepted. Agents can use it now."),
      );
      onDone();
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
        {s.current
          ? t("{who} proposes version {n} instead of version {m}.", {
              who: who(p.by),
              n: p.version,
              m: s.current.version,
            })
          : t("{who} proposes a new skill.", { who: who(p.by) })}{" "}
        <Time at={p.created_at} />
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
  const all = useOp("skills.versions", { id: s.id }, { topics: ["skill_versions"] });
  const [reading, setReading] = useState<number | null>(null);
  const back = useAction("skills.rollback", { onSuccess: () => toast(t("Saved")) });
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

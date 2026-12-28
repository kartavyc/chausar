import { BookOpenCheck } from "lucide-react";
import { type RefObject, useMemo, useState } from "react";
import type { Conversation, LessonHint, LessonTarget, Skill } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { SkillWindow } from "@/features/agents/skills";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Input, Select, Textarea, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";

// A single index of eligible answers for the transcript. Never load skill bodies
// just to show an action, and don't let another workspace reuse a stale hint.
export function useLessonHints(c: Conversation) {
  const ws = useWorkspace();
  const owner = useOwner();
  const supported = useHasAll(["skills.lessons", "skills.teach", "skills.list", "skills.get"]);
  const mode = (ws.settings as { learning?: unknown } | null)?.learning;
  const enabled = Boolean(
    owner &&
    supported &&
    c.kind === "direct" &&
    c.state === "open" &&
    ws.id === c.workspace_id &&
    c.origin !== "history_import" &&
    ws.state === "active" &&
    (mode === undefined || mode === true || mode === "manual"),
  );
  const lessons = useOp(
    "skills.lessons",
    { id: c.id },
    {
      enabled,
      topics: ["messages", "runs", "workspaces", "skills", "skill_versions"],
    },
  );
  return useMemo(
    () => new Map((enabled && !lessons.error ? (lessons.data ?? []) : []).map((h) => [h.message_id, h])),
    [enabled, lessons.data, lessons.error],
  );
}

export function Teach({
  hint,
  conversation,
  access,
  open,
  setOpen,
  compact,
  returnTo,
}: {
  hint: LessonHint;
  conversation: string;
  access?: string[];
  open: boolean;
  setOpen: (open: boolean) => void;
  compact: boolean;
  returnTo: RefObject<HTMLButtonElement | null>;
}) {
  const [view, setView] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  return (
    <>
      {!compact && (
        <IconButton
          size="sm"
          icon={BookOpenCheck}
          label={t("Teach a correction")}
          onClick={() => setOpen(true)}
        />
      )}
      {open && (
        <Correction
          conversation={conversation}
          hint={hint}
          access={access ?? []}
          returnTo={compact ? returnTo : undefined}
          close={() => setOpen(false)}
          done={(id) => {
            setOpen(false);
            setSaved(id);
            setView(id);
          }}
        />
      )}
      {saved && (
        <Button size="sm" kind="ghost" onClick={() => setView(saved)}>
          {t("Saved skill")}
        </Button>
      )}
      {view && <SkillWindow id={view} onClose={() => setView(null)} />}
    </>
  );
}

export function SuggestedSkill({ ids }: { ids: string[] }) {
  const [open, setOpen] = useState<string | null>(null);
  return (
    <div className="mt-2 flex flex-wrap items-center gap-2">
      {ids.map((id, n) => (
        <Button key={id} size="sm" icon={BookOpenCheck} onClick={() => setOpen(id)}>
          {ids.length === 1 ? t("Review suggested skill") : t("Review suggestion {n}", { n: n + 1 })}
        </Button>
      ))}
      {open && <SkillWindow id={open} onClose={() => setOpen(null)} />}
    </div>
  );
}

function eligible(s: Skill) {
  return (
    s.state === "active" &&
    !!s.current &&
    !s.proposed &&
    (["owner", "learned", "browser-lesson"].includes(s.origin) || s.origin.startsWith("agent:"))
  );
}

function Correction({
  hint,
  conversation,
  close,
  done,
  access,
  returnTo,
}: {
  hint: LessonHint;
  conversation: string;
  close: () => void;
  done: (id: string) => void;
  access: string[];
  returnTo?: RefObject<HTMLButtonElement | null>;
}) {
  const skills = useOp("skills.list", {}, { topics: ["skills", "skill_versions"] });
  const save = useAction("skills.teach", { quiet: true, onSuccess: (s) => done(s.id) });
  const used = (id: string) => hint.used.includes(id);
  const available = (skills.data ?? [])
    .filter(eligible)
    .sort((a, b) => Number(used(b.id)) - Number(used(a.id)));
  const [picked, setPicked] = useState<Skill | null>();
  const initial = available.filter((s) => used(s.id));
  const pick = picked === undefined && initial.length === 1 ? initial[0] : picked;
  const [rule, setRule] = useState("");
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const target: LessonTarget = pick?.current
    ? { kind: "update", id: pick.id, version: pick.current.version }
    : { kind: "new", name: name.trim(), description: description.trim() };
  const changed = pick && !available.some((s) => s.id === pick.id && s.current?.id === pick.current?.id);
  const ready =
    skills.isSuccess &&
    !changed &&
    !!rule.trim() &&
    (target.kind === "update" || (!!target.name && !!target.description));
  const restricted = access.length > 0 && (!pick || !access.includes(pick.id));
  return (
    <Dialog
      open
      title={t("Teach a correction")}
      width="md"
      returnTo={returnTo}
      onOpenChange={(v) => {
        if (!v && !save.isPending) close();
      }}
      actions={
        <>
          <Button kind="ghost" disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            disabled={!ready}
            busy={save.isPending}
            onClick={() =>
              save.mutate({
                conversation_id: conversation,
                message_id: hint.message_id,
                rule: rule.trim(),
                target,
              })
            }
          >
            {t("Save for future work")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <p className="text-sm text-fg2">
          {t(
            "People in this workspace can read the skill. Only what you write here is added. No chat or attachments are copied.",
          )}
        </p>
        {skills.error ? (
          <ErrorNote error={skills.error} onRetry={() => void skills.refetch()} />
        ) : skills.isPending ? (
          <Waiting />
        ) : (
          <Field
            label={t("Where to save it")}
            hint={t("Only active local skills without a pending suggestion can be updated.")}
          >
            <Select
              value={pick?.id ?? "new"}
              disabled={save.isPending}
              onChange={(id) => {
                setPicked(available.find((s) => s.id === id) ?? null);
                save.reset();
              }}
              options={[
                { value: "new", label: t("New skill") },
                ...available.map((s) => ({
                  value: s.id,
                  label: used(s.id) ? t("{name} · Used here", { name: s.name }) : s.name,
                })),
              ]}
            />
          </Field>
        )}
        {changed && (
          <p role="alert" className="text-sm text-fail">
            {t("This skill changed. Choose it again to review the latest steps.")}
          </p>
        )}
        {pick?.current ? (
          <div className="rounded-lg border border-line p-3 text-sm">
            <p className="font-medium">{t("Existing steps · Version {n}", { n: pick.current.version })}</p>
            <p className="mt-1 max-h-36 overflow-auto whitespace-pre-wrap wrap-anywhere text-fg2">
              {pick.current.body}
            </p>
          </div>
        ) : (
          <>
            <Field label={t("Skill name")}>
              <Input
                maxLength={64}
                value={name}
                disabled={save.isPending}
                onChange={(e) => setName(e.target.value)}
              />
            </Field>
            <Field label={t("When to use it")}>
              <Input
                maxLength={500}
                value={description}
                disabled={save.isPending}
                onChange={(e) => setDescription(e.target.value)}
              />
            </Field>
          </>
        )}
        <Field label={pick ? t("Add this rule at the end") : t("What should change next time?")}>
          <Textarea
            rows={3}
            maxLength={2000}
            value={rule}
            disabled={save.isPending}
            placeholder={t("For example, check the customer’s time zone before proposing a meeting.")}
            onChange={(e) => {
              setPicked(pick ?? null);
              setRule(e.target.value);
            }}
          />
        </Field>
        <p className="text-sm text-fg2">
          {restricted
            ? t("This agent cannot use that skill. Saving won’t change its access.")
            : t("Agents with access can use this straight away. Permissions stay the same.")}
        </p>
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

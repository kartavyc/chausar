import { BookOpen, FileText, FolderOpen, Upload } from "lucide-react";
import { useRef, useState } from "react";
import type { Skill } from "@/contracts";
import { asError, useCall, useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, List, Row, Section, Status, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { agentName } from "../agents/names";
import { SkillWindow } from "../agents/skills";
import { useAgents } from "../agents/use-agents";
import { readSkill, safeName, type ImportPlan } from "./skill-file";

const origin = "skill-file";
const topics = ["skills", "skill_versions"];

export function useFileSkills(enabled: boolean, words: string[]) {
  const owner = useOwner();
  const can = useHasAll(["skills.list", "skills.get", "agents.list"]);
  const ws = useWorkspace();
  const show = Boolean(enabled && owner && can);
  const list = useOp("skills.list", {}, { enabled: show, topics });
  const items = show
    ? (list.data ?? []).filter(
        (s) =>
          s.origin === origin &&
          s.workspace_id === ws.id &&
          words.every((w) => (s.name + " " + s.description).toLowerCase().includes(w)),
      )
    : [];
  return { items, error: show && list.error, loading: show && list.isLoading };
}

export function FileSkills({ items }: { items: Skill[] }) {
  const [open, choose] = useState<string>();
  return (
    <Section title={t("Skills from files")}>
      <List>
        {items.map((s) => (
          <Row
            key={s.id}
            lead={<BookOpen size={18} aria-hidden />}
            title={s.name}
            sub={s.description}
            meta={
              <Status tone={s.state === "active" ? "done" : "quiet"}>
                {s.state === "active" ? t("Enabled") : t("Not enabled")}
              </Status>
            }
            onOpen={() => choose(s.id)}
          />
        ))}
      </List>
      {open && items.some((s) => s.id === open) && (
        <SkillWindow id={open} onClose={() => choose(undefined)} />
      )}
    </Section>
  );
}

export function ImportSkill({ explain = false }: { explain?: boolean }) {
  const owner = useOwner();
  const can = useHasAll(["skills.save", "skills.list", "skills.get", "agents.list"]);
  const server = useCurrentServer();
  const ws = useWorkspace();
  if (!owner || !can) return null;
  const action = <Entry key={JSON.stringify([server.id, ws.id])} />;
  return explain ? (
    <div className="flex flex-wrap items-center gap-3">
      <p className="min-w-36 flex-1 text-sm text-fg2">
        {t("Already have a SKILL.md? Add one skill without a package.")}
      </p>
      {action}
    </div>
  ) : (
    action
  );
}

function Entry() {
  const [open, setOpen] = useState(false);
  const [saved, setSaved] = useState<string | null>(null);
  return (
    <>
      <Button size="sm" icon={Upload} onClick={() => setOpen(true)}>
        {t("Import skill")}
      </Button>
      {open && (
        <Picker
          close={() => setOpen(false)}
          done={(id) => {
            setOpen(false);
            setSaved(id);
          }}
        />
      )}
      {saved && <SkillWindow id={saved} onClose={() => setSaved(null)} />}
    </>
  );
}

function Picker({ close, done }: { close: () => void; done: (id: string) => void }) {
  const single = useRef<HTMLInputElement>(null);
  const folder = useRef<HTMLInputElement>(null);
  const [error, setError] = useState("");
  const [reading, setReading] = useState(false);
  const [plan, setPlan] = useState<ImportPlan>();
  const ticket = useRef(0);
  async function choose(input: HTMLInputElement) {
    if (!input.files?.length) return;
    const current = ++ticket.current;
    const files = input.files.length > 51 ? [] : Array.from(input.files);
    input.value = "";
    setReading(true);
    setError("");
    try {
      if (!files.length)
        throw new Error(t("Use one SKILL.md up to 200 KB and up to 50 supporting files totalling 1 MB."));
      const preview = await readSkill(files);
      if (current === ticket.current) setPlan(preview);
    } catch (e) {
      if (current === ticket.current)
        setError(e instanceof Error ? e.message : t("Choose another skill file."));
    } finally {
      if (current === ticket.current) setReading(false);
    }
  }
  if (plan) return <Review plan={plan} reset={() => setPlan(undefined)} close={close} done={done} />;
  return (
    <Dialog open title={t("Import skill")} onOpenChange={(o) => !o && close()}>
      <div className="space-y-4">
        <p>
          {t(
            "Bring in instructions you trust. Choose one SKILL.md or its folder if it needs supporting files.",
          )}
        </p>
        <div className="rounded-xl border border-dashed border-line-strong bg-hover p-5 text-center">
          <div className="flex flex-wrap justify-center gap-2">
            <input
              hidden
              ref={single}
              type="file"
              accept=".md"
              aria-label={t("Skill file")}
              onChange={(e) => void choose(e.currentTarget)}
            />
            <Button icon={FileText} kind="primary" disabled={reading} onClick={() => single.current?.click()}>
              {t("Choose SKILL.md")}
            </Button>
            <input
              hidden
              ref={folder}
              type="file"
              multiple
              {...{ webkitdirectory: "" }}
              aria-label={t("Skill folder")}
              onChange={(e) => void choose(e.currentTarget)}
            />
            <Button icon={FolderOpen} disabled={reading} onClick={() => folder.current?.click()}>
              {t("Choose folder")}
            </Button>
          </div>
          <p className="mt-3 text-sm text-fg2">
            {t("Supporting files can be Markdown, TXT, JSON or CSV. Leave out scripts and sign-in details.")}
          </p>
        </div>
        {reading && <Waiting />}
        {error && (
          <p role="alert" className="text-fail">
            {error}
          </p>
        )}
        <p className="text-sm text-fg2">
          {t("You’ll review the files on this device before anything is added to your workspace.")}
        </p>
      </div>
    </Dialog>
  );
}

function Review({
  plan,
  reset,
  close,
  done,
}: {
  plan: ImportPlan;
  reset: () => void;
  close: () => void;
  done: (id: string) => void;
}) {
  const [name, rename] = useState(plan.name);
  const ws = useWorkspace();
  const { team, query } = useAgents();
  const list = useOp("skills.list", {}, { topics });
  const agents = team.filter((a) => !a.skills?.length).map((a) => agentName(a, { always: true }));
  const call = useCall();
  const lock = useRef(false);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<ReturnType<typeof asError>>();
  const uncertain = failed && failed.code !== "conflict" && failed.code !== "invalid_input";
  const slug = safeName(name);
  const exists = !uncertain && (list.data?.some((s) => s.name === slug) || failed?.code === "conflict");
  const ready = !!slug && !exists && !failed && !!list.data && !!query.data && !query.error && !list.error;
  async function install() {
    if (!ready || lock.current) return;
    lock.current = true;
    setSaving(true);
    try {
      const skill = await call("skills.save", {
        create_only: true,
        origin,
        skill_md: plan.instructions(slug),
        files: plan.files,
      });
      done(skill.id);
    } catch (e) {
      setFailed(asError(e));
      void list.refetch();
      setSaving(false);
      lock.current = false;
    }
  }
  return (
    <Dialog
      open
      width="lg"
      title={t("Review skill")}
      onOpenChange={(o) => !o && !lock.current && close()}
      actions={
        <>
          <Button kind="ghost" disabled={saving} onClick={uncertain ? close : reset}>
            {uncertain ? t("Close") : t("Choose again")}
          </Button>
          <Button kind="primary" busy={saving} disabled={!ready} onClick={() => void install()}>
            {t("Install and enable")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Field label={t("Skill name")}>
          <Input
            maxLength={96}
            disabled={saving || uncertain}
            value={name}
            onChange={(e) => {
              rename(e.target.value);
              setFailed(undefined);
            }}
          />
        </Field>
        {!slug && (
          <p role="alert" className="text-fail">
            {t("Use a name with letters or numbers.")}
          </p>
        )}
        {exists && (
          <p role="alert" className="text-fail">
            {t("That name is already in use. Choose another name to keep both skills.")}
          </p>
        )}
        <div>
          <p className="mb-1 text-sm font-medium">{t("Instructions to install")}</p>
          <Plain text={plan.instructions(slug || plan.name || "skill")} />
          {plan.files.map((f) => (
            <details key={f.path} className="border-b border-line py-2">
              <summary className="cursor-pointer break-all text-sm font-medium">{f.path}</summary>
              <Plain text={f.text} />
            </details>
          ))}
        </div>
        <div className="space-y-1.5 rounded-lg bg-wash p-3 text-sm">
          <p className="font-medium">
            {t("Everyone in {workspace} can read these files after installation.", { workspace: ws.name })}
          </p>
          <p>
            {t(
              "Agents with default skill access can use this right away, including future agents. Other agents keep their current choices.",
            )}
          </p>
          {agents.length > 0 && (
            <p className="break-words text-fg2">
              {t("Default access now · {names}", { names: agents.join(", ") })}
            </p>
          )}
          <p className="text-fg2">
            {t(
              "Agents can follow these instructions with their existing tools. No tools or accounts are added.",
            )}
          </p>
        </div>
        {list.error ? (
          <ErrorNote error={list.error} />
        ) : query.error ? (
          <ErrorNote error={query.error} />
        ) : (
          (!list.data || !query.data) && <Waiting />
        )}
        {failed && !exists && <ErrorNote error={failed} />}
        {uncertain && (
          <p role="alert">{t("Installation could not be confirmed. Check Installed before trying again.")}</p>
        )}
      </div>
    </Dialog>
  );
}

function Plain({ text }: { text: string }) {
  return (
    <pre
      tabIndex={0}
      className="max-h-56 overflow-auto whitespace-pre-wrap break-words rounded-md bg-inner p-3 text-sm"
    >
      {text}
    </pre>
  );
}

import { BookOpen, FileText, FolderOpen, Upload } from "lucide-react";
import { useRef, useState } from "react";
import type { Skill } from "@/contracts";
import { asError, useCall, useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, List, Row, Section, Status, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { agentName } from "../agents/names";
import { SkillWindow } from "../agents/skills";
import { useAgents } from "../agents/use-agents";
import { librarySkills } from "./local-skills";
import { PackReview } from "./skill-pack-review";
import { fileSkillOrigin as origin, readPack, type PackEntry } from "./skill-pack";
import { ImageReview, Inspect, Plain, Revision, SharedFiles, SupportingFiles } from "./skill-revision";
import { ScriptReview } from "./skill-resources";
import { skillZip } from "./skill-zip";
import { isSkillImage } from "./skill-image";
import {
  isSkillScript,
  readSkill,
  safeName,
  skillFolders,
  skillImportGuidance,
  type SkillFolder,
  type ImportPlan,
} from "./skill-file";

const topics = ["skills", "skill_versions"];

export function useFileSkills(enabled: boolean, words: string[]) {
  const owner = useOwner();
  const can = useHasAll(["skills.list", "skills.get", "agents.list"]);
  const ws = useWorkspace();
  const show = Boolean(enabled && owner && can);
  const list = useOp("skills.list", {}, { enabled: show, topics });
  const items = show && !list.error ? librarySkills(list.data ?? [], ws.id, words) : [];
  const setup = items.filter((s) => s.state !== "active" || s.proposed || s.flag);
  return { items, setup, error: show && list.error, loading: show && list.isLoading };
}

export function FileSkills({ items }: { items: Skill[] }) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const groups = [items.filter((s) => s.origin === origin), items.filter((s) => s.origin !== origin)];
  return (
    <>
      {groups.map((skills, i) =>
        skills.length ? (
          <Library key={JSON.stringify([server.id, ws.id, i])} items={skills} files={i === 0} />
        ) : null,
      )}
    </>
  );
}

function Library({ items, files }: { items: Skill[]; files: boolean }) {
  const [open, choose] = useState<string>();
  const [base, inspect] = useState<Skill>();
  const latest = base && items.find((s) => s.id === base.id && s.workspace_id === base.workspace_id);
  const ws = useWorkspace();
  return (
    <Section title={files ? t("Skills from files") : t("Workspace skills")}>
      <List>
        {items.map((s) => (
          <Row
            key={s.id}
            lead={<BookOpen size={18} aria-hidden />}
            title={s.name}
            sub={[
              s.proposed?.description ?? s.description,
              s.current && t("Revision {n}", { n: s.current.version }),
            ]
              .filter(Boolean)
              .join(" · ")}
            meta={
              s.proposed || s.flag ? (
                <Status tone="needs">{s.proposed ? t("Read and decide") : t("Needs you")}</Status>
              ) : (
                <Status tone={s.state === "active" ? "done" : "quiet"}>
                  {s.state === "active" ? t("Enabled") : t("Not enabled")}
                </Status>
              )
            }
            onOpen={() => choose(s.id)}
            stack
            showActions
            actions={
              files && s.current ? (
                <Button size="sm" onClick={() => inspect(s)}>
                  {t("Review files")}
                </Button>
              ) : (
                <Button size="sm" onClick={() => choose(s.id)}>
                  {s.proposed ? t("Read and decide") : t("View skill")}
                </Button>
              )
            }
          />
        ))}
      </List>
      {base && ws.id === base.workspace_id && (
        <Picker
          key={base.id}
          base={base}
          latest={latest}
          close={() => inspect(undefined)}
          done={(id) => {
            inspect(undefined);
            choose(id);
          }}
        />
      )}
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
  const status = useStatus();
  if (owner === false || !can || status.state === "denied") return null;
  const action = <Entry key={JSON.stringify([server.id, ws.id])} authorized={owner === true} />;
  return explain ? (
    <div className="flex flex-wrap items-center gap-3">
      {owner && (
        <p className="min-w-36 flex-1 text-sm text-fg2">
          {t("Import a SKILL.md, a skill folder or a local pack.")}
        </p>
      )}
      {action}
    </div>
  ) : (
    action
  );
}

function Entry({ authorized }: { authorized: boolean }) {
  const [open, setOpen] = useState(false);
  const [saved, setSaved] = useState<string | null>(null);
  return (
    <>
      {authorized && (
        <Button size="sm" icon={Upload} onClick={() => setOpen(true)}>
          {t("Import skill")}
        </Button>
      )}
      {open && (
        <Picker
          authorized={authorized}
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

function Picker({
  close,
  done,
  base,
  latest,
  authorized = true,
}: {
  close: () => void;
  done: (id: string) => void;
  base?: Skill;
  latest?: Skill;
  authorized?: boolean;
}) {
  const [picking, start] = useState(!base);
  const [folders, list] = useState<SkillFolder[]>([]);
  const single = useRef<HTMLInputElement>(null);
  const archive = useRef<HTMLInputElement>(null);
  const folder = useRef<HTMLInputElement>(null);
  const [error, setError] = useState("");
  const [reading, setReading] = useState(false);
  const [plan, setPlan] = useState<ImportPlan>();
  const [pack, setPack] = useState<PackEntry[]>();
  const ticket = useRef(0);
  async function choose(input: FileList | SkillFolder) {
    const current = ++ticket.current;
    setReading(true);
    setError("");
    try {
      const pack = "folder" in input;
      const files = pack
        ? input.files
        : input.length === 1 && !input[0]!.webkitRelativePath && /\.zip$/i.test(input[0]!.name)
          ? await skillZip(input[0]!)
          : Array.from(input);
      if (current !== ticket.current) return;
      if (!pack) {
        const groups = skillFolders(files);
        if (groups.length) {
          list(groups);
          return;
        }
      }
      const preview = await readSkill(files, {
        allowScripts: true,
        ...(pack && { name: input.name, folder: input.folder, shared: input.shared }),
        keep: base?.current?.files,
      });
      if (current === ticket.current) setPlan(preview);
    } catch (e) {
      if (current === ticket.current)
        setError(e instanceof Error ? e.message : t("Choose another skill file."));
    } finally {
      if (current === ticket.current) setReading(false);
    }
  }
  function select(input: HTMLInputElement) {
    if (!input.files?.length) return;
    void choose(input.files);
    input.value = "";
  }
  async function reviewPack() {
    const current = ++ticket.current;
    setReading(true);
    setError("");
    try {
      const entries = await readPack(folders);
      if (current === ticket.current) setPack(entries);
    } catch (e) {
      if (current === ticket.current)
        setError(e instanceof Error ? e.message : t("Choose another skill file."));
    } finally {
      if (current === ticket.current) setReading(false);
    }
  }
  if (pack)
    return (
      <PackReview entries={pack} authorized={authorized} close={close} reset={() => setPack(undefined)} />
    );
  if (!authorized) return null;
  if (base && !picking)
    return <Inspect base={base} latest={latest} close={close} choose={() => start(true)} />;
  if (plan) {
    const props = { plan, reset: () => setPlan(undefined), close, done };
    return base ? <Revision {...props} base={base} latest={latest} /> : <Review {...props} />;
  }
  if (folders.length)
    return (
      <Dialog
        open
        title={t("Choose one skill")}
        onOpenChange={(o) => !o && close()}
        actions={
          <>
            <Button
              disabled={reading}
              onClick={() => {
                list([]);
                setError("");
              }}
            >
              {t("Choose again")}
            </Button>
            {!base && folders.length > 1 && (
              <Button kind="primary" disabled={reading} onClick={() => void reviewPack()}>
                {t("Review all skills in this pack")}
              </Button>
            )}
          </>
        }
      >
        <p className="mb-3 text-fg2">
          {base
            ? t(
                "Only the chosen folder and shared files it links to will be read. Everything else stays on this device.",
              )
            : t(
                "Choose one folder or review all skill folders together. Shared files are only read when a skill links to them.",
              )}
        </p>
        <List>
          {folders.map((f) => (
            <Row
              key={f.name}
              lead={<FolderOpen size={18} aria-hidden />}
              title={f.name}
              sub={t("Files · {count}", { count: f.files.length })}
              onOpen={reading ? undefined : () => void choose(f)}
            />
          ))}
        </List>
        {reading && <Waiting />}
        {error && (
          <p role="alert" className="mt-2 text-fail">
            {error}
          </p>
        )}
      </Dialog>
    );
  return (
    <Dialog
      open
      title={base ? t("Update {name}", { name: base.name }) : t("Import skill")}
      onOpenChange={(o) => !o && close()}
    >
      <div className="space-y-4">
        <p>
          {base
            ? t(
                "Choose SKILL.md to keep supporting files, or a folder or ZIP to replace them. You’ll review all changes first.",
              )
            : t(
                "Choose a trusted SKILL.md, skill folder or ZIP. You’ll review the skills before installing.",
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
              onChange={(e) => select(e.currentTarget)}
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
              onChange={(e) => select(e.currentTarget)}
            />
            <Button icon={FolderOpen} disabled={reading} onClick={() => folder.current?.click()}>
              {t("Choose folder")}
            </Button>
            <input
              hidden
              ref={archive}
              type="file"
              accept=".zip,application/zip"
              aria-label={t("Skill ZIP")}
              onChange={(e) => select(e.currentTarget)}
            />
            <Button icon={FileText} disabled={reading} onClick={() => archive.current?.click()}>
              {t("Choose ZIP")}
            </Button>
          </div>
          <p className="mt-3 text-sm text-fg2">{skillImportGuidance()}</p>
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
  const [images, setImages] = useState(false);
  const [scripts, setScripts] = useState(false);
  const hasScripts = plan.files.some((f) => isSkillScript(f.path));
  const hasImages = plan.files.some((f) => isSkillImage(f.path));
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
  const ready =
    (!hasImages || images) &&
    (!hasScripts || scripts) &&
    !!slug &&
    !exists &&
    !failed &&
    !!list.data &&
    !!query.data &&
    !query.error &&
    !list.error;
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
              setImages(false);
              setScripts(false);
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
          <SharedFiles plan={plan} />
          <SupportingFiles files={plan.files} />
          {hasImages && (
            <ImageReview checked={images} onChange={setImages} disabled={saving || !!uncertain} />
          )}
          {hasScripts && (
            <ScriptReview checked={scripts} onChange={setScripts} disabled={saving || !!uncertain} />
          )}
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

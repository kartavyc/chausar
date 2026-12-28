import { useEffect, useRef, useState } from "react";
import type { Skill, SkillFile, SkillVersion } from "@/contracts";
import { asError, useCall, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Waiting } from "@/kit";
import { agentName } from "../agents/names";
import { hasSkill } from "../agents/skill-access";
import { useAgents } from "../agents/use-agents";
import { safeName, type ImportPlan } from "./skill-file";
import { inspectImage, isSkillImage } from "./skill-image";
import { sameSkillRevision } from "./skill-pack";

export function Plain({ text }: { text: string }) {
  return (
    <pre
      tabIndex={0}
      className="max-h-56 overflow-auto whitespace-pre-wrap break-words rounded-md bg-inner p-3 text-sm"
    >
      {text}
    </pre>
  );
}

function FileContent({ path, text }: SkillFile) {
  return isSkillImage(path) ? <ImagePreview key={path} path={path} text={text} /> : <Plain text={text} />;
}

function ImagePreview({ path, text }: SkillFile) {
  const [result, setResult] = useState<{ text: string; info?: Awaited<ReturnType<typeof inspectImage>> }>();
  useEffect(() => {
    let active = true;
    void inspectImage(path, text).then(
      (info) => active && setResult({ text, info }),
      () => active && setResult({ text }),
    );
    return () => {
      active = false;
    };
  }, [path, text]);
  if (result?.text !== text) return <Waiting />;
  if (!result.info) return <p role="alert">{t("This image could not be verified. Choose another image.")}</p>;
  const { format, width, height, size } = result.info;
  return (
    <figure className="space-y-1">
      <figcaption className="text-sm text-fg2">
        {t("{format} · {size} bytes · {width} × {height} pixels", { format, size, width, height })}
      </figcaption>
      <img
        src={text}
        alt={path}
        loading="lazy"
        className="max-h-56 max-w-full rounded-md bg-inner object-contain"
      />
    </figure>
  );
}

export function SupportingFiles({ files }: { files: SkillFile[] }) {
  return files.map((file) => (
    <details key={file.path} open={isSkillImage(file.path)} className="border-b border-line py-2">
      <summary className="cursor-pointer break-all text-sm font-medium">{file.path}</summary>
      <FileContent {...file} />
    </details>
  ));
}

export function ImageReview({
  checked,
  onChange,
  disabled,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled: boolean;
}) {
  return (
    <Checkbox
      checked={checked}
      onChange={onChange}
      disabled={disabled}
      label={t("I reviewed the new or changed images and agree to share them with this workspace.")}
    />
  );
}

type Target = { base: Skill; latest?: Skill; close: () => void };

const changed = ({ base, latest }: Target) => !sameSkillRevision(base, latest);

const changedMessage = () => t("This skill changed. Close and review its latest version first.");

export function Current({ version }: { version: SkillVersion }) {
  return (
    <div className="space-y-2">
      <p className="font-medium">{t("Current version {n}", { n: version.version })}</p>
      <p className="text-sm text-fg2 wrap-anywhere">{version.description}</p>
      <Plain text={version.body} />
      {!!version.meta && Object.keys(version.meta).length > 0 && (
        <details>
          <summary className="cursor-pointer text-sm font-medium">{t("Other details in SKILL.md")}</summary>
          <Plain text={JSON.stringify(version.meta, null, 2)} />
        </details>
      )}
    </div>
  );
}

export function Inspect(props: Target & { choose: () => void }) {
  const { base, close, choose } = props;
  const can = useHas("skills.save");
  const available =
    can &&
    safeName(base.name) === base.name &&
    base.state === "active" &&
    !!base.current &&
    !base.proposed &&
    !changed(props);
  return (
    <Dialog
      open
      width="lg"
      title={t("Files for {name}", { name: base.name })}
      onOpenChange={(o) => !o && close()}
      actions={
        <>
          <Button kind="ghost" onClick={close}>
            {t("Close")}
          </Button>
          {available && (
            <Button kind="primary" onClick={choose}>
              {t("Update from file or folder")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        {changed(props) ? (
          <p role="alert" className="text-fail">
            {changedMessage()}
          </p>
        ) : (
          !available && (
            <p className="text-fg2">
              {t("Only enabled skills without a pending suggestion can be updated here.")}
            </p>
          )
        )}
        {base.current && (
          <>
            <Current version={base.current} />
            <SupportingFiles files={base.current.files} />
          </>
        )}
      </div>
    </Dialog>
  );
}

export function compareFiles(previous: SkillVersion | undefined, plan: ImportPlan) {
  const before = new Map(previous?.files.map((f) => [f.path, f.text]));
  const after = new Map(plan.files.map((f) => [f.path, f.text]));
  return Array.from(new Set([...before.keys(), ...after.keys()]))
    .map((path) => {
      const old = before.get(path);
      const next = after.get(path);
      const state =
        next === undefined
          ? t("Removed")
          : old === undefined
            ? t("Added")
            : old === next
              ? t("Unchanged")
              : t("Changed");
      return { path, old, next, state };
    })
    .sort((a, b) => Number(a.old === a.next) - Number(b.old === b.next));
}

export function needsImageReview(rows: ReturnType<typeof compareFiles>) {
  return rows.some(({ path, old, next }) => isSkillImage(path) && next !== undefined && old !== next);
}

export function SupportingChanges({
  rows,
  version,
}: {
  rows: ReturnType<typeof compareFiles>;
  version?: number;
}) {
  if (!rows.length) return null;
  return (
    <div>
      <h3 className="font-medium">{t("Supporting files")}</h3>
      {rows.map(({ path, old, next, state }) => (
        <details key={path} open={isSkillImage(path)} className="border-b border-line py-2">
          <summary className="cursor-pointer text-sm font-medium wrap-anywhere">
            {state} · {path}
          </summary>
          {version !== undefined && old !== undefined && next !== undefined && old !== next ? (
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="min-w-0 space-y-2">
                <p className="text-sm text-fg2">{t("Current version {n}", { n: version })}</p>
                <FileContent path={path} text={old} />
              </div>
              <div className="min-w-0 space-y-2">
                <p className="text-sm text-fg2">{t("Replacement file")}</p>
                <FileContent path={path} text={next} />
              </div>
            </div>
          ) : (
            <FileContent path={path} text={next ?? old ?? ""} />
          )}
        </details>
      ))}
    </div>
  );
}

/** What a pack's shared files mean for one skill, shown before it is saved. */
export function SharedFiles({ plan }: { plan: ImportPlan }) {
  if (!plan.shared) return null;
  const { copied, unlinked } = plan.shared;
  return (
    <div className="space-y-1.5 text-sm">
      {!!copied.length && (
        <>
          <p className="font-medium wrap-anywhere">
            {t("Shared files copied into this skill · {names}", { names: copied.join(", ") })}
          </p>
          <p className="text-fg2">
            {t(
              "Links to these files now point to the copies. Each skill keeps its own copies, so update every skill that uses a shared file when it changes.",
            )}
          </p>
        </>
      )}
      {!!unlinked.length && (
        <details>
          <summary className="cursor-pointer text-fg2">
            {t("Shared files this skill does not link to · {count}", { count: unlinked.length })}
          </summary>
          <p className="mt-1 text-fg2 wrap-anywhere">
            {t("These will not be installed with this skill · {names}", { names: unlinked.join(", ") })}
          </p>
        </details>
      )}
    </div>
  );
}

export function Revision(
  props: Target & { plan: ImportPlan; reset: () => void; done: (id: string) => void },
) {
  const { base, close, done, reset, plan } = props;
  const current = base.current!;
  const ws = useWorkspace();
  const call = useCall();
  const can = useHas("skills.save");
  const { team, query } = useAgents();
  const [images, setImages] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const [renamed, setRenamed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<ReturnType<typeof asError>>();
  const lock = useRef(false);
  const rows = compareFiles(current, plan);
  const removed = rows.filter((r) => r.next === undefined);
  const names = team.filter((a) => hasSkill(a, base)).map((a) => agentName(a, { always: true }));
  const rename = plan.name !== base.name;
  const stale = changed(props) || failed?.code === "conflict" || ws.id !== base.workspace_id || !can;
  const uncertain = failed && failed.code !== "conflict" && failed.code !== "invalid_input";
  const ready =
    !stale &&
    !failed &&
    !!query.data &&
    !query.error &&
    (!removed.length || confirmed) &&
    (!needsImageReview(rows) || images) &&
    (!rename || renamed);
  async function update() {
    if (lock.current || !ready) return;
    lock.current = true;
    setBusy(true);
    try {
      const result = await call("skills.save", {
        id: base.id,
        expected_version: current.version,
        skill_md: plan.instructions(base.name),
        files: plan.files,
      });
      done(result.id);
    } catch (e) {
      setFailed(asError(e));
      setBusy(false);
      lock.current = false;
    }
  }
  return (
    <Dialog
      open
      width="lg"
      title={t("Update {name}", { name: base.name })}
      onOpenChange={(o) => !o && !lock.current && close()}
      actions={
        <>
          <Button kind="ghost" disabled={busy} onClick={stale || uncertain ? close : reset}>
            {stale || uncertain ? t("Close") : t("Choose again")}
          </Button>
          <Button kind="primary" disabled={!ready} busy={busy} onClick={() => void update()}>
            {t("Save new version")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="space-y-1.5 rounded-lg bg-wash p-3 text-sm">
          <p className="font-medium">
            {t("This changes the instructions in {workspace}. Agent access stays the same.", {
              workspace: ws.name,
            })}
          </p>
          {!!names.length && (
            <p className="wrap-anywhere">
              {t("Can use the new version · {names}", { names: names.join(", ") })}
            </p>
          )}
          <p>{t("Everyone in the workspace can read these files. You can go back to an earlier version.")}</p>
        </div>
        <div className="grid gap-3 sm:grid-cols-2">
          <div className="min-w-0">
            <Current version={current} />
          </div>
          <div className="min-w-0 space-y-2">
            <p className="font-medium">{t("Replacement instructions")}</p>
            <Plain text={plan.instructions(base.name)} />
          </div>
        </div>
        {rename && (
          <Checkbox
            checked={renamed}
            onChange={setRenamed}
            disabled={busy}
            label={t("Use the instructions from {from} but keep the name {to}.", {
              from: plan.name,
              to: base.name,
            })}
          />
        )}
        <SharedFiles plan={plan} />
        <SupportingChanges rows={rows} version={current.version} />
        {needsImageReview(rows) && <ImageReview checked={images} onChange={setImages} disabled={busy} />}
        {!!removed.length && (
          <Checkbox
            checked={confirmed}
            onChange={setConfirmed}
            disabled={busy}
            label={t("Leave out the files marked as removed in this version.")}
          />
        )}
        {query.error ? <ErrorNote error={query.error} /> : !query.data && <Waiting />}
        {uncertain ? (
          <p role="alert">{t("Update unconfirmed. Check the installed version before trying again.")}</p>
        ) : stale ? (
          <p role="alert" className="text-fail">
            {changedMessage()}
          </p>
        ) : (
          failed && <ErrorNote error={failed} />
        )}
      </div>
    </Dialog>
  );
}

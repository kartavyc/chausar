import { MoveNotice, TransferredTeam } from "./transfer-team";
import { Diagnostics } from "@/features/privacy/controls";
import { Download, Upload } from "lucide-react";
import { useRef, useState } from "react";
import type { Inspected } from "@/contracts";
import { asError, useAction, useChosenWorkspace, useHas, useHasAll, useOp, useWorkspace } from "@/engine";
import type { EngineError } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Code, ErrorNote, Facts, Load, Progress, Section, bytes, date, toast } from "@/kit";
import { WorkspacePause } from "./workspace-pause";
import { Arrival, PutBack } from "./arrival";
import { Backups } from "./backups";
import { InstanceTransfer } from "./instance-transfer";
import { useDownload, useSendFile } from "./upload";
import { useCan, useOwner } from "@/shell/role";
import { SettingTarget } from "./target";
import { exportWorkspaceOps, importWorkspaceOps } from "./targets";

export function Data() {
  const ws = useWorkspace();
  // Taking a workspace along or bringing one in is the owner's (Admin); a viewer backs up nothing.
  const can = useCan();
  const owner = useOwner();
  const canExport = useHasAll(exportWorkspaceOps) && owner;
  const canImport = useHasAll(importWorkspaceOps) && owner;
  const teamReview = useHasAll(["transfer.review_team", "transfer.match_author"]) && owner;
  const canWake = useHas("transfer.waking") && owner === true;
  const backup = useAction("system.backup");
  // Backups the owner can see and bring back, where the engine has them.
  const listed = useHas("backups.list");
  const asleep = useOp("transfer.waking", { workspace_id: ws.id }, { enabled: canWake });
  return (
    <>
      {asleep.data?.hold?.why === "put_back" && <PutBack />}
      {(asleep.data?.hold?.why === "arrived" || asleep.data?.hold?.why === "put_back") && (
        <Arrival workspaceId={ws.id} name={ws.name} putBack={asleep.data.hold.why === "put_back"} />
      )}
      {teamReview && <TransferredTeam key={ws.id} name={ws.name} />}
      <WorkspacePause />
      {listed ? (
        <SettingTarget name="backups" className="mb-10 last:mb-0">
          <Backups />
        </SettingTarget>
      ) : (
        <Section title={t("Back up the data")}>
          <p className="mb-3 text-fg2">
            {t("A copy of the data of every workspace, kept where Chausar runs. The files are not in it.")}
          </p>
          {can("system.backup") ? (
            <Button busy={backup.isPending} onClick={() => backup.mutate({})}>
              {t("Back up now")}
            </Button>
          ) : (
            <p className="text-sm text-mute">{t("Only people who may work here can back up.")}</p>
          )}
          {backup.data && (
            <div className="mt-3" role="status">
              <p className="mb-1.5">{t("Saved {size} to", { size: bytes(backup.data.bytes) })}</p>
              <Code value={backup.data.path} />
            </div>
          )}
        </Section>
      )}
      {canExport && (
        <SettingTarget name="export-workspace" className="mb-10">
          <TakeAlong />
        </SettingTarget>
      )}
      <Diagnostics />
      {canImport && (
        <SettingTarget name="import-workspace" className="mb-10">
          <BringIn />
        </SettingTarget>
      )}
      <InstanceTransfer />
      <Engine />
    </>
  );
}

/** One workspace in one file, files and pictures included, and what stays here. */
function TakeAlong() {
  const ws = useWorkspace();
  const plan = useOp("transfer.plan", {});
  const download = useDownload();
  const save = (r: { url: string; name: string }) => {
    void download(r.url, r.name).catch(() =>
      toast({ title: t("Could not download this workspace. Export it again."), tone: "trouble" }),
    );
  };
  const out = useAction("transfer.export", {
    onSuccess: save,
  });
  return (
    <Section title={t("Take one workspace with you")}>
      <p className="mb-2 text-fg2">
        {t(
          "One file with everything in {name}, files and pictures included, to bring in on another Chausar. Keys and passwords never go along.",
          { name: ws.name },
        )}
      </p>
      <MoveNotice />
      <Load query={plan} rows={3}>
        {(p) => (
          <>
            {/* Twenty careful sentences: there for whoever asks, folded away for everyone else. */}
            <details className="mb-3 text-fg2">
              <summary className="cursor-pointer">{t("What stays here:")}</summary>
              <ul className="mt-1 list-disc pl-5">
                {p.stays.map((s) => (
                  <li key={s}>{said(s)}</li>
                ))}
              </ul>
            </details>
          </>
        )}
      </Load>
      <Button icon={Download} busy={out.isPending} onClick={() => out.mutate({ workspace_id: ws.id })}>
        {t("Export it")}
      </Button>
      {out.isPending && (
        <p className="mt-2 text-fg2" role="status">
          {t("Making the file. A large workspace takes a while.")}
        </p>
      )}
      {out.data && (
        <p className="mt-2" role="status">
          {t("{size} with {n} records and {files} files. If it did not download, ", {
            size: bytes(out.data.size),
            n: out.data.rows,
            files: out.data.pieces,
          })}
          <button className="underline" onClick={() => save(out.data!)}>
            {t("download it here")}
          </button>
          .
        </p>
      )}
      {out.data && out.data.missing > 0 && (
        <p className="mt-1 text-fg2">
          {tn(
            out.data.missing,
            "1 file was already missing here and is not in it.",
            "{n} files were already missing here and are not in it.",
          )}
        </p>
      )}
    </Section>
  );
}

/** A workspace file: sent in pieces, checked whole, then brought in asleep. */
function BringIn() {
  const [, choose] = useChosenWorkspace();
  const pick = useRef<HTMLInputElement>(null);
  const send = useSendFile();
  const [sending, setSending] = useState<{ name: string; sent: number; size: number } | null>(null);
  const [failed, setFailed] = useState<EngineError | null>(null);
  const [file, setFile] = useState<{ id: string; seen: Inspected } | null>(null);
  const look = useAction("transfer.inspect");
  const bring = useAction("transfer.import", {
    onSuccess: (r) => {
      setFile(null);
      toast(t("{name} is here, asleep until you switch it on", { name: r.name }));
      choose(r.workspace_id);
    },
  });
  const start = async (f: File | undefined) => {
    if (!f) return;
    setFailed(null);
    setFile(null);
    setSending({ name: f.name, sent: 0, size: f.size });
    try {
      const id = await send(f, (sent) => setSending({ name: f.name, sent, size: f.size }));
      setSending(null);
      look.mutate({ file_id: id }, { onSuccess: (seen) => setFile({ id, seen }) });
    } catch (e) {
      setSending(null);
      setFailed(asError(e));
    }
  };
  const rows = file ? Object.values(file.seen.rows).reduce((a, b) => a + b, 0) : 0;
  return (
    <Section title={t("Bring in a workspace")}>
      <p className="mb-3 text-fg2">
        {t(
          "A file exported from another Chausar. It arrives asleep: nothing in it acts until you have seen what would start and switched it on.",
        )}
      </p>
      <Button icon={Upload} busy={!!sending || look.isPending} onClick={() => pick.current?.click()}>
        {t("Choose the file")}
      </Button>
      <input
        ref={pick}
        type="file"
        accept=".chausar"
        hidden
        onChange={(e) => {
          void start(e.target.files?.[0]);
          e.target.value = "";
        }}
      />
      {sending && (
        <div className="mt-3" role="status">
          <p className="mb-1.5">{t("Sending {name}", { name: sending.name })}</p>
          <Progress value={sending.sent} of={sending.size} label={t("Sent")} />
        </div>
      )}
      {look.isPending && (
        <p className="mt-3 text-fg2" role="status">
          {t("Checking the whole file")}
        </p>
      )}
      {(failed ?? look.error ?? bring.error) && (
        <ErrorNote className="mt-3" error={(failed ?? look.error ?? bring.error)!} />
      )}
      {file && (
        <div className="mt-3">
          <Facts
            rows={[
              [t("Workspace"), file.seen.name],
              [t("Made"), date(file.seen.made_at, { year: true })],
              [t("Records"), String(rows)],
              [
                t("Files and pictures"),
                tn(file.seen.pieces, "1, {size}", "{n}, {size}", { size: bytes(file.seen.bytes) }),
              ],
            ]}
          />
          {file.seen.here ? (
            <p className="mt-2 text-fg2">
              {t("This workspace is here already, so it cannot be brought in again.")}
            </p>
          ) : (
            <Button
              kind="primary"
              className="mt-3"
              busy={bring.isPending}
              onClick={() => bring.mutate({ file_id: file.id })}
            >
              {t("Bring it in")}
            </Button>
          )}
        </div>
      )}
    </Section>
  );
}

/** How the engine is doing, and what to send when asking for help. */
function Engine() {
  const has = useHas("system.resources");
  const now = useOp("system.resources", {}, { enabled: has });
  const [open, setOpen] = useState(false);
  const logs = useOp("system.logs", { lines: 200 }, { enabled: open });
  return (
    <Section title={t("This Chausar")}>
      {has && (
        <Load query={now} rows={3}>
          {(r) => (
            <Facts
              className="pt-1"
              rows={[
                [t("Version"), r.version],
                [t("Its data"), bytes(r.data_bytes)],
                [t("Free space"), bytes(r.disk_free)],
                [t("Memory"), bytes(r.engine_memory)],
              ]}
            />
          )}
        </Load>
      )}
      <Button kind="ghost" className="-ml-3 mt-3" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? t("Hide the log") : t("Show the log")}
      </Button>
      {open && <Load query={logs}>{(l) => <Code value={l.join("\n")} tall className="mt-2" />}</Load>}
    </Section>
  );
}

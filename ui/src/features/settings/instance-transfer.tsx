import { Download, Upload } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { InstanceApplied, InstanceExported, InstanceGuidance, InstancePreview } from "@/contracts";
import { asError, useCall, useCurrentServer, useHasAll, useOperations, useWorkspace } from "@/engine";
import type { EngineError } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, ErrorNote, Section, bytes } from "@/kit";
import { useOwner } from "@/shell/role";
import { SettingTarget } from "./target";
import { instanceTransferOps } from "./targets";
import { useDownload, useSendFile } from "./upload";

const maxZipSize = 8 * 1024 * 1024;

export function InstanceTransfer() {
  const owner = useOwner();
  const available = useHasAll(instanceTransferOps);
  const server = useCurrentServer();
  const workspace = useWorkspace();
  if (!owner || !available) return null;
  return (
    <SettingTarget name="instance-transfer" className="mb-10">
      <Section title={t("Transfer agents between servers")}>
        <div key={JSON.stringify([server.id, workspace.id])} className="grid gap-6">
          <p className="text-fg2">{t("Server · {name}", { name: server.name })}</p>
          <ExportZip />
          <ImportZip workspace={workspace.name} />
        </div>
      </Section>
    </SettingTarget>
  );
}

// Keep the one-use URL and private text out of the query and mutation caches.
function useTransferRequest<Step extends string>() {
  const pending = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState<Step>();
  const [error, setError] = useState<EngineError | { message: string }>();
  useEffect(() => () => pending.current?.abort(), []);

  async function attempt(step: Step, run: (signal: AbortSignal) => Promise<void>) {
    if (pending.current) return;
    const request = new AbortController();
    pending.current = request;
    setBusy(step);
    setError(undefined);
    try {
      await run(request.signal);
    } catch (e) {
      if (!request.signal.aborted) setError(asError(e));
    } finally {
      pending.current = null;
      if (!request.signal.aborted) setBusy(undefined);
    }
  }

  return { busy, error, setError, attempt };
}

function GuidanceText({ guidance }: { guidance: InstanceGuidance }) {
  return (
    <dl className="grid gap-2 border-l-2 border-line pl-3 text-sm">
      {[
        [t("Server instructions"), guidance.instructions],
        [t("Server reply style"), guidance.personality],
      ].map(
        ([label, text]) =>
          text && (
            <div key={label}>
              <dt className="font-medium">{label}</dt>
              <dd dir="auto" className="whitespace-pre-wrap wrap-anywhere">
                {text}
              </dd>
            </div>
          ),
      )}
    </dl>
  );
}

function ExportZip() {
  const schema = useOperations().data?.get("transfer.instance_export")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const [includeSettings, setIncludeSettings] = useState(false);
  const [includeGuidance, setIncludeGuidance] = useState(false);
  const [downloadState, setDownloadState] = useState<"ready" | "saving" | "started" | "failed">("ready");
  const { busy, error, setError, attempt } = useTransferRequest<"prepare">();
  const call = useCall();
  const download = useDownload();
  const [archive, setArchive] = useState<InstanceExported>();
  const saving = downloadState === "saving";

  function reset() {
    setDownloadState("ready");
    setArchive(undefined);
    setError(undefined);
  }

  function prepare() {
    void attempt("prepare", async (signal) => {
      reset();
      const zip = await call(
        "transfer.instance_export",
        {
          include_settings: includeSettings,
          ...(includeGuidance && { include_guidance: true }),
        },
        signal,
      );
      if (!signal.aborted) setArchive(zip);
    });
  }

  async function save() {
    if (!archive) return;
    setDownloadState("saving");
    try {
      await download(archive.url, archive.name);
      setDownloadState("started");
    } catch {
      setDownloadState("failed");
    }
  }

  return (
    <div className="grid gap-2">
      <h3 className="font-medium">{t("Export from this server")}</h3>
      <p className="text-fg2">
        {t(
          "The ZIP includes custom agents from all active workspaces and their assigned text skills. Archived agents stay behind.",
        )}
      </p>
      <details className="text-fg2">
        <summary className="cursor-pointer">{t("What stays behind")}</summary>
        <p className="mt-1">
          {t(
            "The built-in lead, chat history, memories, workspace files, automation, permissions, accounts and model settings stay on this server.",
          )}
        </p>
      </details>
      <p className="text-fg2">
        {t(
          "Check agent profiles, instructions and skill text for private information before sharing the ZIP.",
        )}
      </p>
      <Checkbox
        label={t("Include the server’s browser language")}
        checked={includeSettings}
        disabled={!!busy || saving}
        onChange={(checked) => {
          setIncludeSettings(checked);
          reset();
        }}
      />
      {!!schema?.properties?.include_guidance && (
        <>
          <Checkbox
            label={t("Include server instructions and reply style")}
            checked={includeGuidance}
            disabled={!!busy || saving}
            onChange={(checked) => {
              setIncludeGuidance(checked);
              reset();
            }}
          />
          {includeGuidance && (
            <p className="text-sm text-fg2">
              {t("Anyone with the ZIP can read this text. Check it for private details before downloading.")}
            </p>
          )}
        </>
      )}
      <div>
        <Button busy={!!busy} disabled={saving} onClick={prepare}>
          {t("Prepare ZIP")}
        </Button>
      </div>
      {error && <ErrorNote error={error} />}
      {downloadState === "failed" && (
        <ErrorNote error={{ message: t("The download failed. Prepare a new ZIP and try again.") }} />
      )}
      {archive && (
        <div role="status" className="text-sm text-fg2">
          <p>
            {t("{agents} agents · {skills} skills · {size}", {
              agents: archive.agents,
              skills: archive.skills,
              size: bytes(archive.size),
            })}
          </p>
          <Names label={t("Settings in the ZIP")} names={archive.settings} />
          <Skipped count={archive.skipped} />
          {includeGuidance && !archive.server_guidance && (
            <p>
              {t(
                "Server instructions and reply style were left out. Check for empty text, links or private details.",
              )}
            </p>
          )}
          {downloadState === "started" && <p>{t("Download started.")}</p>}
        </div>
      )}
      {archive && (downloadState === "ready" || saving) && (
        <>
          {archive.server_guidance && <GuidanceText guidance={archive.server_guidance} />}
          <div>
            <Button icon={Download} busy={saving} onClick={() => void save()}>
              {t("Download ZIP")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

function ImportZip({ workspace }: { workspace: string }) {
  const input = useRef<HTMLInputElement>(null);
  const call = useCall();
  const send = useSendFile();
  const { busy, error, setError, attempt } = useTransferRequest<"preview" | "apply">();
  const [file, setFile] = useState<{ id: string; name: string; preview: InstancePreview }>();
  const [keys, setKeys] = useState<string[]>([]);
  const [includeSettings, setIncludeSettings] = useState(false);
  const [result, setResult] = useState<InstanceApplied>();
  const [includeGuidance, setIncludeGuidance] = useState(false);

  function preview(zip: File) {
    void attempt("preview", async (signal) => {
      setFile(undefined);
      setResult(undefined);
      setKeys([]);
      setIncludeSettings(false);
      setIncludeGuidance(false);
      if (!/\.zip$/i.test(zip.name) || zip.size === 0 || zip.size > maxZipSize) {
        setError({ message: t("Choose a Chausar ZIP file up to 8 MiB.") });
        return;
      }
      const id = await send(zip, () => {});
      if (signal.aborted) return;
      const preview = await call("transfer.instance_preview", { file_id: id }, signal);
      if (!signal.aborted) setFile({ id, name: zip.name, preview });
    });
  }

  const canImportGuidance = !!file?.preview.server_guidance && file.preview.guidance_blocked === false;
  const ready = keys.length > 0 || includeSettings || (canImportGuidance && includeGuidance);
  function apply() {
    if (!file || !ready) return;
    void attempt("apply", async (signal) => {
      const { id, preview } = file;
      setFile(undefined);
      const added = await call("transfer.instance_apply", {
        file_id: id,
        seen: preview.seen,
        keys,
        include_settings: includeSettings,
        ...(canImportGuidance && includeGuidance && { include_guidance: true }),
      });
      if (!signal.aborted) setResult(added);
    });
  }

  return (
    <div className="grid gap-2 border-t border-line pt-4">
      <h3 className="font-medium">{t("Import into {name}", { name: workspace })}</h3>
      <p className="text-fg2">
        {t(
          "Agents arrive paused in suggest-only mode. Copies get a new name if their name is already taken. Imported skills wait for review.",
        )}
      </p>
      <p className="text-fg2">
        {t(
          "Review imported profiles, instructions and skill text for private information before resuming agents.",
        )}
      </p>
      <p className="text-sm text-fg2">{t("Choose a Chausar ZIP file up to 8 MiB.")}</p>
      <div>
        <Button
          icon={Upload}
          busy={busy === "preview"}
          disabled={busy === "apply"}
          onClick={() => input.current?.click()}
        >
          {t("Choose ZIP")}
        </Button>
        <input
          ref={input}
          aria-label={t("Agent transfer ZIP")}
          type="file"
          accept=".zip"
          hidden
          onChange={(event) => {
            const zip = event.target.files?.[0];
            event.target.value = "";
            if (zip) preview(zip);
          }}
        />
      </div>
      {error && <ErrorNote error={error} />}
      {file && (
        <div className="grid gap-3 rounded-lg border border-line p-3">
          <h4 className="font-medium wrap-anywhere">{t("Review {name}", { name: file.name })}</h4>
          <Skipped count={file.preview.skipped} />
          {file.preview.agents.length > 0 && (
            <fieldset className="grid gap-2">
              <legend className="mb-1 text-sm text-fg2">
                {t("Choose agents to import with their assigned skills")}
              </legend>
              {file.preview.agents.map((agent) => (
                <div className="wrap-anywhere" key={agent.key}>
                  <Checkbox
                    label={
                      agent.role ? t("{name} · {role}", { name: agent.name, role: agent.role }) : agent.name
                    }
                    checked={keys.includes(agent.key)}
                    onChange={(checked) =>
                      setKeys((current) =>
                        checked ? [...current, agent.key] : current.filter((key) => key !== agent.key),
                      )
                    }
                  />
                  <Names label={t("Assigned skills")} names={agent.skills} />
                </div>
              ))}
            </fieldset>
          )}
          {file.preview.settings.length > 0 && (
            <div>
              <Checkbox
                label={t("Import the browser language")}
                checked={includeSettings}
                onChange={setIncludeSettings}
              />
              <Names label={t("Settings available to import")} names={file.preview.settings} />
              <p className="text-sm text-fg2">
                {t("This setting is added only if the server has no browser language set.")}
              </p>
            </div>
          )}
          {file.preview.server_guidance && (
            <div className="grid gap-2">
              <h5 className="font-medium">{t("Server instructions and style")}</h5>
              <GuidanceText guidance={file.preview.server_guidance} />
              {canImportGuidance ? (
                <>
                  <p className="text-sm text-fg2">
                    {t(
                      "These instructions and defaults apply to all workspaces on this server from the next reply. AI providers may receive this text and people may see it in replies. Only import text you trust.",
                    )}
                  </p>
                  <Checkbox
                    label={t("Import instructions and reply style for the whole server")}
                    checked={includeGuidance}
                    onChange={setIncludeGuidance}
                  />
                </>
              ) : (
                <p className="text-sm text-fg2">
                  {t("This server already has instructions or a reply style. Its text will stay unchanged.")}
                </p>
              )}
            </div>
          )}
          {!file.preview.agents.length && !file.preview.settings.length && !canImportGuidance && (
            <p className="text-fg2">{t("This ZIP has nothing available to import here.")}</p>
          )}
          <div>
            <Button kind="primary" disabled={!ready} onClick={apply}>
              {t("Import selection")}
            </Button>
          </div>
        </div>
      )}
      {busy === "apply" && <p role="status">{t("Importing the selection…")}</p>}
      {result && (
        <div role="status" className="grid gap-1">
          <p className="font-medium">{t("Import finished")}</p>
          <Names label={t("Agents added")} names={result.agents} />
          <Names label={t("Skills added")} names={result.skills} />
          <Names
            label={t("Settings added")}
            names={result.settings.map((name) =>
              name === "agents.server_guidance" ? t("Server instructions and style") : name,
            )}
          />
        </div>
      )}
    </div>
  );
}

function Names({ label, names }: { label: string; names: string[] }) {
  return names.length > 0 ? (
    <p className="text-sm wrap-anywhere text-fg2">
      {t("{label} · {names}", { label, names: names.join(", ") })}
    </p>
  ) : null;
}

function Skipped({ count }: { count: number }) {
  return count > 0 ? (
    <p className="text-sm text-fg2">{tn(count, "1 item was skipped.", "{n} items were skipped.")}</p>
  ) : null;
}

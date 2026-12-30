import { Download, Upload } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { InstanceApplied, InstanceExported, InstancePreview } from "@/contracts";
import { asError, useCall, useCurrentServer, useOperations, useWorkspace } from "@/engine";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Section, bytes } from "@/kit";
import { useInstanceTransferAccess } from "./instance-transfer-access";
import { maxZipSize, useInstanceTransferFiles } from "./instance-transfer-files";
import { RoutineNotice, RoutineText } from "./instance-transfer-routines";
import { GuidanceText, ImportedNames, Names, Skipped, delivery } from "./instance-transfer-review";
import { SettingTarget } from "./target";

export function InstanceTransfer() {
  const available = useInstanceTransferAccess();
  const server = useCurrentServer();
  const workspace = useWorkspace();
  if (!available) return null;
  return (
    <SettingTarget name="instance-transfer" className="mb-10">
      <Section title={t("Transfer agents between servers")}>
        <div key={JSON.stringify([server.id, workspace.id])} className="grid min-w-0 gap-6">
          <p className="text-fg2">{t("Server · {name}", { name: server.name })}</p>
          <p className="text-fg2">
            {t("Use the workspace menu to choose the server and the workspace where agents will be added.")}
          </p>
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
  useLayoutEffect(() => () => pending.current?.abort(), []);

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

function ExportZip() {
  const schema = useOperations().data?.get("transfer.instance_export")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const [includeDelivery, setIncludeDelivery] = useState(false);
  const [includeSettings, setIncludeSettings] = useState(false);
  const [includeGuidance, setIncludeGuidance] = useState(false);
  const [includeRoutines, setIncludeRoutines] = useState(false);
  const [downloaded, setDownloaded] = useState(false);
  const { busy, error, setError, attempt } = useTransferRequest<"prepare" | "download">();
  const call = useCall();
  const { download } = useInstanceTransferFiles();
  const [archive, setArchive] = useState<InstanceExported>();

  function reset() {
    setDownloaded(false);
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
          ...(includeDelivery && { include_delivery: true }),
          ...(includeRoutines && { include_routines: true }),
          ...(includeGuidance && { include_guidance: true }),
        },
        signal,
      );
      if (!signal.aborted) setArchive(zip);
    });
  }

  function save() {
    if (!archive) return;
    void attempt("download", async (signal) => {
      setArchive(undefined);
      await download(archive.url, archive.name, archive.size, signal);
      if (!signal.aborted) setDownloaded(true);
    });
  }

  return (
    <div className="grid min-w-0 gap-2">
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
            "The built-in lead, chat history, memories, workspace files, active schedules, permissions, accounts and model settings stay on this server.",
          )}
        </p>
      </details>
      <p className="text-fg2">
        {t(
          "Check business names, agent profiles, instructions and skill text for private information before sharing the ZIP.",
        )}
      </p>
      <Checkbox
        label={t("Include the server’s browser language")}
        checked={includeSettings}
        disabled={!!busy}
        onChange={(checked) => {
          setIncludeSettings(checked);
          reset();
        }}
      />
      {!!schema?.properties?.include_delivery && (
        <Checkbox
          label={t("Include when new messages reach a busy agent")}
          checked={includeDelivery}
          disabled={!!busy}
          onChange={(checked) => {
            setIncludeDelivery(checked);
            reset();
          }}
        />
      )}
      {!!schema?.properties?.include_routines && (
        <>
          <Checkbox
            label={t("Include recurring agent routines")}
            checked={includeRoutines}
            disabled={!!busy}
            onChange={(checked) => {
              setIncludeRoutines(checked);
              reset();
            }}
          />
          {includeRoutines && (
            <p className="text-sm text-fg2">
              {t("Anyone with the ZIP can read the schedules and prompts. Review them before downloading.")}
            </p>
          )}
        </>
      )}
      {!!schema?.properties?.include_guidance && (
        <>
          <Checkbox
            label={t("Include server instructions and reply style")}
            checked={includeGuidance}
            disabled={!!busy}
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
        <Button busy={busy === "prepare"} disabled={busy === "download"} onClick={prepare}>
          {t("Prepare ZIP")}
        </Button>
      </div>
      {error && <ErrorNote error={error} />}
      {busy === "download" && <p role="status">{t("Downloading ZIP…")}</p>}
      {downloaded && <p role="status">{t("Download started.")}</p>}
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
          {includeDelivery && (
            <p>
              {archive.join_reply == null
                ? t("No saved message delivery choice was included.")
                : delivery(archive.join_reply)}
            </p>
          )}
          <Skipped count={archive.skipped} />
          <RoutineNotice skipped={archive.skipped_routines} />
          {includeRoutines && !archive.routines?.length && <p>{t("No routines were included.")}</p>}
          {includeGuidance && !archive.server_guidance && (
            <p>
              {t(
                "Server instructions and reply style were left out. Check for empty text, links or private details.",
              )}
            </p>
          )}
        </div>
      )}
      {archive && (
        <>
          {archive.routines?.map((item) => (
            <div key={item.key} className="min-w-0 border-l-2 border-line pl-3 wrap-anywhere">
              <p className="font-medium">{item.title}</p>
              {item.business && (
                <p className="text-sm text-fg2">{t("Source business · {name}", { name: item.business })}</p>
              )}
              <RoutineText item={item} />
            </div>
          ))}
          {archive.server_guidance && <GuidanceText guidance={archive.server_guidance} />}
          <div>
            <Button icon={Download} onClick={save}>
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
  const { upload } = useInstanceTransferFiles();
  const { busy, error, setError, attempt } = useTransferRequest<"preview" | "apply">();
  const [file, setFile] = useState<{ id: string; name: string; preview: InstancePreview }>();
  const [keys, setKeys] = useState<string[]>([]);
  const [routineKeys, setRoutineKeys] = useState<string[]>([]);
  const [includeDelivery, setIncludeDelivery] = useState(false);
  const [includeSettings, setIncludeSettings] = useState(false);
  const [again, setAgain] = useState(false);
  const [result, setResult] = useState<InstanceApplied>();
  const [includeGuidance, setIncludeGuidance] = useState(false);

  function preview(zip: File) {
    void attempt("preview", async (signal) => {
      setFile(undefined);
      setAgain(false);
      setResult(undefined);
      setKeys([]);
      setRoutineKeys([]);
      setIncludeSettings(false);
      setIncludeDelivery(false);
      setIncludeGuidance(false);
      if (!/\.zip$/i.test(zip.name) || zip.size === 0 || zip.size > maxZipSize) {
        setError({ message: t("Choose a Chausar ZIP file up to 8 MiB.") });
        return;
      }
      const id = await upload(zip, signal);
      if (signal.aborted) return;
      const preview = await call("transfer.instance_preview", { file_id: id }, signal);
      if (!signal.aborted) setFile({ id, name: zip.name, preview });
    });
  }

  const canImportGuidance = !!file?.preview.server_guidance && file.preview.guidance_blocked === false;
  const ready =
    (!file?.preview.previous || again) &&
    (keys.length > 0 || includeSettings || includeDelivery || (canImportGuidance && includeGuidance));
  function apply() {
    if (!file || !ready) return;
    void attempt("apply", async (signal) => {
      const { id, preview } = file;
      setFile(undefined);
      const added = await call(
        "transfer.instance_apply",
        {
          file_id: id,
          seen: preview.seen,
          ...(again && { repeat: true }),
          keys,
          ...(routineKeys.length > 0 && { routine_keys: routineKeys }),
          include_settings: includeSettings,
          ...(includeDelivery && { include_delivery: true }),
          ...(canImportGuidance && includeGuidance && { include_guidance: true }),
        },
        signal,
      );
      if (!signal.aborted) setResult(added);
    });
  }

  return (
    <div className="grid min-w-0 gap-2 border-t border-line pt-4">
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
        <div className="grid min-w-0 gap-3 rounded-lg border border-line p-3">
          <h4 className="font-medium wrap-anywhere">{t("Review {name}", { name: file.name })}</h4>
          {file.preview.previous && (
            <div className="grid gap-1 rounded bg-fill p-3">
              <p className="font-medium">{t("The last import from this ZIP finished here.")}</p>
              <ImportedNames result={file.preview.previous} />
              <Checkbox
                label={t("I want to import from this ZIP again. Selected agents will get new copies.")}
                checked={again}
                onChange={setAgain}
              />
            </div>
          )}
          <Skipped count={file.preview.skipped} />
          <RoutineNotice skipped={file.preview.skipped_routines} />
          {file.preview.agents.length > 0 && (
            <fieldset className="grid min-w-0 gap-3">
              <legend className="mb-1 text-sm text-fg2">
                {t("Choose agents to import with their assigned skills")}
              </legend>
              {file.preview.agents.map((agent) => {
                const name = agent.role
                  ? t("{name} · {role}", { name: agent.name, role: agent.role })
                  : agent.name;
                const namesake = file.preview.agents.some(
                  (other) => other.key !== agent.key && other.name === agent.name,
                );
                const routines = file.preview.routines?.filter((item) => item.agent_key === agent.key) ?? [];
                const selected = keys.includes(agent.key);
                return (
                  <div className="grid min-w-0 gap-1 border-t border-line pt-3 wrap-anywhere" key={agent.key}>
                    <Checkbox
                      label={
                        namesake && agent.business
                          ? t("{name} · {business}", { name, business: agent.business })
                          : name
                      }
                      checked={selected}
                      onChange={(checked) => {
                        setKeys((current) =>
                          checked ? [...current, agent.key] : current.filter((key) => key !== agent.key),
                        );
                        if (!checked)
                          setRoutineKeys((current) =>
                            current.filter((key) => !routines.some((r) => r.key === key)),
                          );
                      }}
                    />
                    <p className="text-sm text-fg2">
                      {agent.business
                        ? t("Source business · {name}", { name: agent.business })
                        : t("Source business unavailable")}
                    </p>
                    <Names label={t("Assigned skills")} names={agent.skills} />
                    <dl className="grid gap-1 text-sm">
                      {[
                        [t("Agent description"), agent.description],
                        [t("Agent instructions"), agent.instructions],
                        [t("Agent reply style"), agent.personality],
                      ].map(
                        ([label, text]) =>
                          text && (
                            <div key={label}>
                              <dt className="font-medium">{label}</dt>
                              <dd className="whitespace-pre-wrap wrap-anywhere" dir="auto">
                                {text}
                              </dd>
                            </div>
                          ),
                      )}
                    </dl>
                    {routines.map((item) => (
                      <div className="mt-2 grid min-w-0 gap-1 border-l-2 border-line pl-3" key={item.key}>
                        <Checkbox
                          label={t("Import paused routine · {title}", { title: item.title })}
                          checked={routineKeys.includes(item.key)}
                          disabled={!selected}
                          onChange={(checked) =>
                            setRoutineKeys((current) =>
                              checked ? [...current, item.key] : current.filter((key) => key !== item.key),
                            )
                          }
                        />
                        <RoutineText item={item} />
                      </div>
                    ))}
                  </div>
                );
              })}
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
          {file.preview.delivery_blocked && (
            <p className="text-sm text-fg2">
              {t("This server already has a message delivery choice. It will stay unchanged.")}
            </p>
          )}
          {file.preview.join_reply != null && (
            <Checkbox
              label={delivery(file.preview.join_reply)}
              checked={includeDelivery}
              onChange={setIncludeDelivery}
            />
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
          {!file.preview.agents.length &&
            !file.preview.settings.length &&
            file.preview.join_reply == null &&
            !canImportGuidance && (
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
          <ImportedNames result={result} />
        </div>
      )}
    </div>
  );
}

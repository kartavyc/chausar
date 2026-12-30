import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Check, Download, RefreshCw, Trash2 } from "lucide-react";
import type { OpenCodeRelease } from "@/contracts";
import { type Provider, useOp, useHas, useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, Progress, confirm, toast } from "@/kit";
import { useHostOwner } from "./codex-copies";
import { CodexReleaseChecks, releaseCheck } from "./codex-copies-check";
import { impact, reviewedConnection } from "./continuity";

const mb = (bytes: number) => (bytes / 1000000).toFixed(1);

export function useOpenCodeStatus(enabled = true, polling = false) {
  const here = useHostOwner();
  const has = useHas("providers.opencode_program");
  const available = enabled && here && has;
  const query = useOp(
    "providers.opencode_status",
    {},
    { enabled: available, every: polling ? 1250 : undefined },
  );
  return { query, available };
}

function Details({ copy }: { copy: OpenCodeRelease }) {
  return (
    <details className="text-xs text-mute">
      <summary className="cursor-pointer">{t("File details")}</summary>
      <span className="block font-mono wrap-anywhere">
        {copy.digest.length === 128 ? "SHA-512" : "SHA-256"} · {copy.digest}
      </span>
    </details>
  );
}

export function OpenCodeCopies({ p, inline = false }: { p: Provider; inline?: boolean }) {
  const [open, show] = useState(false);
  const { query: q, available } = useOpenCodeStatus(true, open);
  const cache = useQueryClient();
  const refresh = () => {
    void cache.invalidateQueries({ queryKey: ["providers.opencode_status"] });
    return cache.invalidateQueries({ queryKey: ["providers.list"] });
  };
  const change = useAction("providers.opencode_program", {
    quiet: true,
    onSuccess: (_, input) => {
      void refresh();
      if (input.action === "use" || input.action === "use_system")
        toast(t("OpenCode choice saved for all workspaces on this Mac."));
    },
  });
  const stop = useAction("providers.opencode_program", { quiet: true, onSuccess: refresh });
  const schedule = useAction("providers.opencode_program", { quiet: true, onSuccess: refresh });
  const data = q.data;
  const checks = data && releaseCheck(data);
  const transfer = data?.download;
  const pending = change.isPending ? change.variables?.action : undefined;
  const checking = checks?.outcome === "checking" || pending === "check";
  const fetching = !!transfer || pending === "download" || checking;
  const background = checks?.automatic && data?.selected;
  const refetch = q.refetch;
  useEffect(() => {
    if (!available || open || (!fetching && !background)) return;
    const timer = setInterval(() => void refetch(), fetching ? 1250 : 15000);
    return () => clearInterval(timer);
  }, [available, open, fetching, background, refetch]);
  if (!available) return null;
  if (!data) return q.error ? <ErrorNote error={q.error} onRetry={() => void q.refetch()} /> : null;
  const current = data.copies.find((copy) => copy.digest === data.selected);
  const latest = checks?.outcome === "succeeded" && !checking ? data.available : null;
  const offers = latest && latest.digest !== data.baseline.digest ? [latest, data.baseline] : [data.baseline];
  const busy = !!q.error || !!transfer || checking || change.isPending;
  const full = data.copies.length >= 5;
  const recovery = transfer || pending === "download" ? null : data.download_recovery;
  const installing = inline && p.state === "not_installed";
  const choosing = installing && !transfer && !current && data.copies.length > 0;
  const thisAttempt = transfer && stop.variables?.action === "cancel" && stop.variables.id === transfer.id;
  const cancelling = !!thisAttempt && (stop.isPending || stop.isSuccess);
  const issue = q.error ?? change.error ?? (thisAttempt ? stop.error : null) ?? schedule.error;
  const switching = pending === "use" || pending === "use_system";
  const select = async (copy?: OpenCodeRelease) => {
    const action = copy
      ? t("Use {version}", { version: copy.version })
      : data.system_found
        ? t("Use system copy")
        : t("Use system settings");
    if (
      !(await confirm({
        title: t("Switch OpenCode for all workspaces?"),
        about: [
          copy
            ? t(
                "Chausar will verify and start OpenCode {version} in a temporary folder. Like other apps, it can access your files. No message will be sent.",
                { version: copy.version },
              )
            : data.system_found
              ? t("The next connection will use your system copy and its own settings.")
              : t("OpenCode will be unavailable until you select or install a copy."),
          impact(p, "copy"),
        ]
          .filter(Boolean)
          .join(" "),
        action,
      }))
    )
      return;
    change.mutate(
      copy
        ? { action: "use", digest: copy.digest, revision: data.revision, ...reviewedConnection(p) }
        : { action: "use_system", revision: data.revision },
      { onError: refresh },
    );
  };
  const activity = (
    <>
      {transfer ? (
        <div className="space-y-2">
          <Progress value={transfer.received} of={transfer.total} label={t("Downloading OpenCode")} />
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span role="status">
              {transfer.automatic && t("Automatic download")} {transfer.version} ·{" "}
              {transfer.received === transfer.total
                ? t("Verifying OpenCode…")
                : t("{done} of {size} MB", { done: mb(transfer.received), size: mb(transfer.total) })}
            </span>
            <Button
              size="sm"
              disabled={cancelling || !!q.error}
              onClick={() => stop.mutate({ action: "cancel", id: transfer.id }, { onError: refresh })}
            >
              {cancelling ? t("Cancelling download…") : t("Cancel download")}
            </Button>
          </div>
        </div>
      ) : pending === "download" || switching ? (
        <p role="status">{switching ? t("Verifying OpenCode…") : t("Downloading OpenCode")}</p>
      ) : null}
      {recovery && (
        <p role="status">
          {recovery.outcome === "cancelled"
            ? t("OpenCode {version} download cancelled.", { version: recovery.release.version })
            : recovery.outcome === "interrupted"
              ? t("OpenCode {version} download interrupted.", { version: recovery.release.version })
              : t("OpenCode {version} download failed.", { version: recovery.release.version })}{" "}
          {t("Your selection has not changed.")}
        </p>
      )}
      {issue && <ErrorNote error={issue} onRetry={q.error ? () => void q.refetch() : undefined} />}
    </>
  );
  const panel = (
    <div className="flex flex-col gap-3 text-sm wrap-anywhere">
      <div className="flex flex-wrap justify-between gap-2">
        <p role="status" className="font-medium">
          {current
            ? t("Chausar copy · {version}", { version: current.version })
            : data.system_found
              ? t("System copy")
              : t("No system copy found")}
        </p>
        {current && (
          <Button size="sm" disabled={busy || data.switch_busy || p.connected} onClick={() => void select()}>
            {data.system_found ? t("Use system copy") : t("Use system settings")}
          </Button>
        )}
      </div>
      <p>
        {t(
          "Chausar saves OpenCode from npm separately from your system copy and sign-ins. You can check Zen models without a key. Your OpenCode Go key stays separate.",
        )}
      </p>
      {p.connected && (
        <p>{t("Disconnect OpenCode before switching between the system and Chausar copies.")}</p>
      )}
      {data.switch_busy && (
        <p role="status">{t("OpenCode is busy. Switch copies after work or checks finish.")}</p>
      )}
      <div className="space-y-3 rounded-xl border border-line p-3">
        <Button
          size="sm"
          icon={RefreshCw}
          disabled={busy}
          busy={checking}
          onClick={() => change.mutate({ action: "check" }, { onError: refresh })}
        >
          {checks?.outcome === "failed" ? t("Check again") : t("Check for updates")}
        </Button>
        {offers.map((copy) => {
          const saved = data.copies.some((c) => c.digest === copy.digest);
          return (
            <div key={copy.digest} className="flex flex-wrap items-center justify-between gap-2">
              <div className="min-w-0 flex-1 basis-40">
                <p>
                  {copy === data.baseline ? t("Recommended copy") : t("Latest release")} · {copy.version} ·{" "}
                  {t("{n} MB", { n: mb(copy.bytes) })}
                </p>
                <Details copy={copy} />
              </div>
              {saved ? (
                <span>{t("Already downloaded")}</span>
              ) : (
                <Button
                  size="sm"
                  kind={installing && !choosing && copy === offers[0] ? "primary" : "plain"}
                  icon={Download}
                  disabled={busy || full}
                  onClick={async () => {
                    if (
                      !(await confirm({
                        title: t("Download OpenCode {version}?", { version: copy.version }),
                        about: t(
                          "Chausar will download {size} MB from npm and verify the files. The program stays inactive until you choose it.",
                          { size: mb(copy.bytes) },
                        ),
                        action: t("Download copy"),
                      }))
                    )
                      return;
                    stop.reset();
                    change.mutate(
                      { action: "download", digest: copy.digest, version: copy.version, bytes: copy.bytes },
                      { onError: refresh },
                    );
                  }}
                >
                  {recovery?.release.digest === copy.digest
                    ? t("Retry download")
                    : t("Download {version}", { version: copy.version })}
                </Button>
              )}
            </div>
          );
        })}
        {activity}
        {checks && (
          <CodexReleaseChecks
            openCode
            check={checks}
            pending={schedule.isPending}
            disabled={!!q.error}
            managed={!!current}
            waiting={data.switch_busy}
            full={full}
            setHourly={(hourly) =>
              schedule.mutate(
                { action: "check", hourly, preference: checks.preference },
                { onError: refresh },
              )
            }
            setAutomatic={(enabled, preference) =>
              schedule.mutate(
                { action: "automatic_downloads", enabled, preference, revision: data.revision },
                { onError: refresh },
              )
            }
          />
        )}
      </div>
      {!!data.copies.length && <h3 className="font-medium">{t("Saved in Chausar")}</h3>}
      {data.copies.map((copy) => (
        <div key={copy.digest} className="flex flex-wrap items-center gap-2">
          <div className="min-w-0 flex-1 basis-28">
            {copy.version}
            <Details copy={copy} />
          </div>
          {copy.digest === data.selected ? (
            <span className="inline-flex items-center gap-1">
              <Check size={14} />
              {t("Selected")}
            </span>
          ) : (
            <>
              <Button
                size="sm"
                disabled={busy || data.switch_busy || (!current && p.connected)}
                kind={choosing && data.copies.length === 1 ? "primary" : "plain"}
                onClick={() => void select(copy)}
              >
                {t("Use {version}", { version: copy.version })}
              </Button>
              <IconButton
                icon={Trash2}
                label={t("Remove {version}", { version: copy.version })}
                disabled={busy}
                onClick={async () => {
                  if (
                    await confirm({
                      title: t("Remove OpenCode {version}?", { version: copy.version }),
                      about: t(
                        "Only this downloaded copy is removed. Your chats and sign-in stay on this Mac.",
                      ),
                      action: t("Remove copy"),
                      danger: true,
                    })
                  )
                    change.mutate(
                      { action: "remove", revision: data.revision, digest: copy.digest },
                      { onError: refresh },
                    );
                }}
              />
            </>
          )}
        </div>
      ))}
      {current && !p.connected && (
        <p>{t("Choose Check OpenCode models to review access and list available models.")}</p>
      )}
    </div>
  );
  return (
    <>
      <Button
        size="sm"
        kind={installing && !open && !transfer ? "primary" : p.state === "not_installed" ? "plain" : "ghost"}
        aria-expanded={inline ? open : undefined}
        aria-haspopup={inline ? undefined : "dialog"}
        onClick={() => show(!open)}
      >
        {choosing
          ? t("Choose a copy")
          : p.state === "not_installed"
            ? t("Get OpenCode")
            : t("Manage OpenCode")}
        {!inline && transfer && (
          <span role="status">{Math.floor((100 * transfer.received) / transfer.total)}%</span>
        )}
      </Button>
      {inline ? (
        open ? (
          <div className="mt-3 rounded-xl border border-line p-3">{panel}</div>
        ) : (
          <div className="text-sm">{activity}</div>
        )
      ) : (
        open && (
          <Dialog
            open
            title={t("OpenCode on this Mac")}
            onOpenChange={show}
            actions={<Button onClick={() => show(false)}>{t("Close")}</Button>}
          >
            {panel}
          </Dialog>
        )
      )}
    </>
  );
}

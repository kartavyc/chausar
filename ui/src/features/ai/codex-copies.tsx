import { type ReactNode, useEffect, useState } from "react";
import { Check, Download, Laptop, RefreshCw, Trash2 } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import type { CodexAction, CodexProgram } from "@/contracts";
import { type Provider, useAction, useCurrentServer, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, Progress, confirm, toast } from "@/kit";
import { CodexReleaseChecks, releaseCheck } from "./codex-copies-check";
import { continuity, impact, reviewedConnection, savedAccount } from "./continuity";
import { CodexDownloadRecovery } from "./codex-copies-recovery";

const mb = (n: number) => (n / 1000000).toFixed(1);

/** The destination is the host itself. A paired device may be an owner too. */
export function useHostOwner() {
  const url = new URL(useCurrentServer().url);
  const me = useOp("people.me", {}).data;
  const here =
    ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname) &&
    me?.role === "owner" &&
    !me.device_id &&
    me.host_owner !== false;
  return here;
}

export function useCodexStatus(enabled = true, polling = false) {
  const here = useHostOwner();
  const hasProgram = useHas("providers.codex_program");
  const available = enabled && hasProgram && here;
  const query = useOp(
    "providers.codex_status",
    {},
    { enabled: available, every: polling ? 1250 : undefined },
  );
  return { available, query };
}

export function CodexCopies({ p, inline = false }: { p: Provider; inline?: boolean }) {
  const [open, show] = useState(false);
  const { available, query: q } = useCodexStatus(true, open);
  const cache = useQueryClient();
  const refresh = () => {
    void cache.invalidateQueries({ queryKey: ["providers.codex_status"] });
    return cache.invalidateQueries({ queryKey: ["providers.list"] });
  };
  const change = useAction("providers.codex_program", {
    quiet: true,
    onSuccess: async (out: CodexProgram, input) => {
      const refreshed = refresh();
      if (input.action === "use" || input.action === "use_system") {
        // An accepted switch may still be waiting for active work.
        if (inline) await refreshed;
        toast(
          out.pending_switch
            ? t("Codex will switch automatically when current work finishes.")
            : t("Codex choice saved for all workspaces on this Mac."),
        );
      }
    },
  });
  const cancel = useAction("providers.codex_program", { quiet: true, onSuccess: refresh });
  const schedule = useAction("providers.codex_program", { quiet: true, onSuccess: refresh });
  const data = q.data;
  const checks = data && releaseCheck(data);
  const queued = data?.pending_switch;
  const busyNow = data?.switch_busy === true;
  const afterWork = busyNow && !queued && data?.switch_review;
  const switchingBlocked = !!queued || (busyNow && !afterWork);
  const refreshReview = open && !!data && (busyNow || !!continuity(p)?.in_use);
  useEffect(() => {
    if (refreshReview) void cache.invalidateQueries({ queryKey: ["providers.list"] });
  }, [refreshReview, busyNow, cache]);
  const pending = change.isPending ? change.variables?.action : undefined;
  const checking = pending === "check" || checks?.outcome === "checking";
  // Closing the panel leaves work running. Keep reading live host status.
  const fetching = !!data?.download || pending === "download" || (inline && checking);
  const background = checks?.automatic === true && !!data?.selected;
  const refetch = q.refetch;
  useEffect(() => {
    if (!available || open || (!fetching && !background)) return;
    const id = setInterval(() => void refetch(), fetching ? 1500 : 15000);
    return () => clearInterval(id);
  }, [available, open, fetching, background, refetch]);
  if (!available) return null;
  if (!data) return q.error ? <ErrorNote error={q.error} onRetry={() => void q.refetch()} /> : null;
  const current = data.copies.find((c) => c.sha256 === data.selected);
  const checkAgain = checks?.outcome === "failed" || checks?.outcome === "interrupted";
  const latest = checkAgain || checking ? null : data.available;
  const installed = latest && data.copies.some((c) => c.sha256 === latest.sha256);
  const progress = data.download;
  const recovery = progress || (inline && pending === "download") ? undefined : data.download_recovery;
  const retry =
    latest && recovery?.release.sha256 === latest.sha256 && recovery.release.version === latest.version;
  const cancelling =
    progress &&
    cancel.variables?.action === "cancel" &&
    cancel.variables.id === progress.id &&
    (cancel.isPending || cancel.isSuccess);
  const busy = !!queued || !!q.error || !!progress || change.isPending || checks?.outcome === "checking";
  const issue = q.error ?? schedule.error ?? change.error ?? cancel.error;
  const currentLabel = current
    ? t("Chausar copy · {version}", { version: current.version })
    : data.system_found
      ? p.version && !data.revision
        ? t("System copy · {version}", { version: p.version })
        : t("System copy")
      : t("No system copy found");
  const select = async (copy?: { version: string; sha256: string }) => {
    const missing = !copy && !data.system_found;
    const action = copy
      ? t("Use {version}", { version: copy.version })
      : missing
        ? t("Use system settings")
        : t("Use system copy");
    if (missing || continuity(p) || afterWork) {
      const yes = await confirm({
        title: missing ? t("Return to system settings?") : t("Switch Codex for all workspaces?"),
        about: [
          currentLabel,
          savedAccount(p),
          impact(p, "copy"),
          afterWork &&
            t(
              "Current work will finish first. Waiting messages will use the new copy automatically with the same sign-in.",
            ),
          missing
            ? t("No other Codex copy was found. Codex work will wait until a copy is available.")
            : !afterWork &&
              t(
                "The next chat or task will use this copy with the same sign-in. If it fails, choose the previous copy here.",
              ),
        ]
          .filter(Boolean)
          .join(" "),
        action,
      });
      if (!yes) return;
    }
    const review = {
      revision: data.revision,
      ...reviewedConnection(p),
      ...(afterWork ? { switch_review: afterWork } : {}),
    };
    change.mutate(
      copy ? { action: "use", sha256: copy.sha256, ...review } : { action: "use_system", ...review },
      { onError: refresh },
    );
  };
  const target = queued && data.copies.find((copy) => copy.sha256 === queued.sha256);
  const keep = async () => {
    if (
      !queued ||
      !data.switch_review ||
      !(await confirm({
        title: t("Keep the current Codex copy?"),
        about: [
          currentLabel,
          savedAccount(p),
          t("Waiting messages can continue with the current copy and account."),
        ]
          .filter(Boolean)
          .join(" "),
        action: t("Keep current copy"),
      }))
    )
      return;
    const request: CodexAction = {
      action: "cancel_switch",
      id: queued.id,
      revision: data.revision,
      switch_review: data.switch_review,
      ...reviewedConnection(p),
    };
    change.mutate(request, { onError: refresh });
  };
  const verifying = progress && progress.received === progress.total;
  const stage = checking
    ? t("Checking the official release…")
    : pending === "download"
      ? t("Preparing the Codex copy…")
      : pending === "use" || pending === "use_system"
        ? t("Checking the selected Codex copy…")
        : null;
  const activity =
    progress && (!inline || !q.error) ? (
      <div className="mt-3 space-y-2">
        {"automatic" in progress && progress.automatic === true && (
          <p>{t("Automatic download of Codex {version}", { version: progress.version })}</p>
        )}
        {(!inline || (!verifying && progress.total > 0)) && (
          <Progress value={progress.received} of={progress.total} label={t("Downloading Codex")} />
        )}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span role="status">
            {verifying
              ? t("Verifying Codex…")
              : t("{done} of {size} MB", { done: mb(progress.received), size: mb(progress.total) })}
          </span>
          <Button
            size="sm"
            disabled={!!cancelling || !!q.error}
            onClick={() => cancel.mutate({ action: "cancel", id: progress.id }, { onError: refresh })}
          >
            {cancelling ? t("Cancelling download…") : t("Cancel download")}
          </Button>
        </div>
      </div>
    ) : (
      inline &&
      stage && (
        <p className="mt-2 text-fg2" role="status">
          {stage}
        </p>
      )
    );
  const getCopy = p.state === "not_installed" && !current && (inline || !progress);
  const error = issue && <ErrorNote error={issue} onRetry={q.error ? () => void q.refetch() : undefined} />;
  return (
    <>
      <Button
        size="sm"
        kind={getCopy ? "plain" : "ghost"}
        aria-expanded={open}
        onClick={() => show(inline ? !open : true)}
      >
        {getCopy ? t("Get Codex") : t("Manage Codex")}
        {!inline && progress && (
          <span aria-hidden className="tabular-nums">
            {Math.floor((100 * progress.received) / progress.total)}%
          </span>
        )}
      </Button>
      {inline && !open && (
        <div className="text-sm">
          {activity}
          {recovery && <CodexDownloadRecovery recovery={recovery} />}
          {error}
        </div>
      )}
      {open && (
        <CodexCopyPanel inline={inline} close={() => show(false)}>
          <div className="flex flex-col gap-4 text-sm">
            <div className="flex flex-wrap items-center gap-3">
              <Laptop size={23} className="text-mute" />
              <div className="min-w-0 flex-1 basis-40">
                <p className="text-xs text-mute">{t("Program for all workspaces on this Mac")}</p>
                <p className="font-medium wrap-anywhere" role="status">
                  {currentLabel}
                </p>
              </div>
              {current && (
                <Button
                  size="sm"
                  disabled={busy || switchingBlocked || (!!afterWork && !data.system_found)}
                  onClick={() => void select()}
                >
                  {data.system_found ? t("Use system copy") : t("Use system settings")}
                </Button>
              )}
            </div>
            {queued && !q.error && (
              <div className="flex flex-wrap items-center gap-2">
                <p role="status" className="min-w-0 flex-1 basis-48 text-fg2 wrap-anywhere">
                  {queued.needs_review
                    ? t("Codex could not switch safely. Check the copy and account before continuing.")
                    : target
                      ? t("After current work finishes, waiting messages will use Codex {version}.", {
                          version: target.version,
                        })
                      : t("After current work finishes, waiting messages will use the system copy.")}
                </p>
                <Button
                  size="sm"
                  disabled={change.isPending || !data.switch_review}
                  onClick={() => void keep()}
                >
                  {t("Keep current copy")}
                </Button>
              </div>
            )}
            {afterWork && !q.error && (
              <p role="status" className="text-fg2">
                {t("Codex is busy. Choose a copy now and Chausar will switch when work finishes.")}
              </p>
            )}
            {switchingBlocked && !queued && !q.error && (
              <p role="status" className="text-fg2">
                {t(
                  "Codex is busy. Downloading another copy won’t pause messages. Switch copies yourself after work, checks or sign-in finish.",
                )}
              </p>
            )}
            <p className="text-fg2">
              {t(
                "Chausar saves separate copies from OpenAI on GitHub. It tests a copy in a temporary folder when you download it manually or choose to use it. Your other apps and sign-in stay as they are.",
              )}
            </p>
            <div className="rounded-xl border border-line p-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="font-medium">{t("Official release")}</span>
                <Button
                  size="sm"
                  icon={RefreshCw}
                  disabled={busy}
                  busy={change.isPending && change.variables?.action === "check"}
                  onClick={() => {
                    cancel.reset();
                    change.mutate({ action: "check" }, { onError: refresh });
                  }}
                >
                  {checkAgain ? t("Check again") : t("Check for updates")}
                </Button>
              </div>
              {recovery && <CodexDownloadRecovery recovery={recovery} />}
              {(recovery || checkAgain) && (current || data.system_found) && (
                <p className="mt-2 text-fg2">{t("You can keep using the current Codex copy.")}</p>
              )}
              {latest && (
                <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
                  <div className="min-w-0">
                    <p className="font-medium">
                      {latest.version} · {t("{n} MB", { n: mb(latest.bytes) })}
                    </p>
                    <a
                      className="text-fg underline underline-offset-2"
                      href={`https://github.com/openai/codex/releases/tag/rust-v${encodeURIComponent(latest.version)}`}
                      target="_blank"
                      rel="noreferrer"
                    >
                      {t("Release notes")}
                    </a>
                  </div>
                  {installed ? (
                    <span role="status" className="text-fg2">
                      {current?.sha256 === latest.sha256
                        ? t("You’re using this release.")
                        : t("Already downloaded")}
                    </span>
                  ) : (
                    !progress && (
                      <Button
                        kind="primary"
                        size="sm"
                        icon={Download}
                        disabled={busy}
                        onClick={async () => {
                          if (
                            !(await confirm({
                              title: t("Download Codex {version}?", { version: latest.version }),
                              about: t(
                                "Chausar will download {size} MB from GitHub and verify the files. You can choose to use this copy after it is saved.",
                                { size: mb(latest.bytes) },
                              ),
                              action: t("Download copy"),
                            }))
                          )
                            return;
                          cancel.reset();
                          change.mutate(
                            { action: "download", version: latest.version, sha256: latest.sha256 },
                            { onError: refresh },
                          );
                        }}
                      >
                        {retry ? t("Retry download") : t("Download {version}", { version: latest.version })}
                      </Button>
                    )
                  )}
                </div>
              )}
              {(!inline || progress || checks?.outcome !== "checking") && activity}
              {checks && (
                <CodexReleaseChecks
                  check={checks}
                  pending={schedule.isPending}
                  disabled={!!q.error}
                  managed={!!current}
                  waiting={busyNow || !!queued}
                  full={data.copies.length >= 5}
                  setHourly={(hourly) => {
                    const reviewed = checks.preference === undefined ? {} : { preference: checks.preference };
                    schedule.mutate({ action: "check", hourly, ...reviewed }, { onError: refresh });
                  }}
                  setAutomatic={(enabled, preference) =>
                    schedule.mutate(
                      { action: "automatic_downloads", enabled, preference, revision: data.revision },
                      { onError: refresh },
                    )
                  }
                />
              )}
            </div>
            {error}
            {current && !p.connected && (
              <p>
                {inline
                  ? t("Continue with Codex to connect your account.")
                  : t("Close this window and choose Codex from the AI list to connect your account.")}
              </p>
            )}
            {data.copies.length > 0 && (
              <div className="space-y-2">
                <h3 className="font-medium">{t("Saved in Chausar")}</h3>
                {data.copies.map((copy) => (
                  <div key={copy.sha256} className="flex flex-wrap items-center gap-2">
                    <div className="min-w-0 flex-1">
                      <span className="font-medium">{copy.version}</span>
                      <details className="text-xs text-mute">
                        <summary className="cursor-pointer">{t("File details")}</summary>
                        <span className="mt-1 block font-mono wrap-anywhere">SHA-256 · {copy.sha256}</span>
                      </details>
                    </div>
                    {copy.sha256 === data.selected ? (
                      <span className="inline-flex items-center gap-1 text-fg">
                        <Check size={14} />
                        {t("Selected")}
                      </span>
                    ) : (
                      <>
                        <Button
                          size="sm"
                          disabled={busy || switchingBlocked}
                          busy={
                            change.isPending &&
                            change.variables?.action === "use" &&
                            change.variables.sha256 === copy.sha256
                          }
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
                                title: t("Remove Codex {version}?", { version: copy.version }),
                                about: t(
                                  "Only this downloaded copy is removed. Your chats and sign-in stay on this Mac.",
                                ),
                                action: t("Remove copy"),
                                danger: true,
                              })
                            )
                              change.mutate(
                                { action: "remove", revision: data.revision, sha256: copy.sha256 },
                                { onError: refresh },
                              );
                          }}
                        />
                      </>
                    )}
                  </div>
                ))}
              </div>
            )}
            <p className="text-xs text-mute">
              {t(
                "New downloads stay inactive until you choose them. Switch or go back to a saved version when Codex is idle.",
              )}
            </p>
          </div>
        </CodexCopyPanel>
      )}
    </>
  );
}

function CodexCopyPanel({
  inline,
  close,
  children,
}: {
  inline: boolean;
  close: () => void;
  children: ReactNode;
}) {
  return inline ? (
    <div className="mt-3 rounded-xl border border-line p-3">{children}</div>
  ) : (
    <Dialog
      open
      title={t("Codex on this Mac")}
      onOpenChange={(next) => !next && close()}
      actions={<Button onClick={close}>{t("Close")}</Button>}
    >
      {children}
    </Dialog>
  );
}

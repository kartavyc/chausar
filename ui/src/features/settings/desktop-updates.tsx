import { useCallback, useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { t } from "@/i18n";
import { takeUpdateMenuRequest, useUpdateMenuRequest } from "@/shell/desktop-menu";
import { Button, Section, Switch, confirm } from "@/kit";
import { hasVolatileDraft } from "@/features/chat/drafts";
import { audioActive } from "@/features/chat/voice";
import { canSelfUpdate, updateBridge, watchUpdates, type Status, type Request } from "@/shell/desktop-update";
import { followSetting, SettingTarget } from "./target";

type Phase = Exclude<Request["action"], "status"> | "idle" | "current" | "restart" | "waiting";

function message(error: unknown) {
  switch (error) {
    case "busy":
      return t("An update check, download or installation is already in progress. Try again shortly.");
    case "changed":
      return t("The update changed. Check again to review the new version.");
    case "preference_changed":
      return t("The update preference changed in another window. Review it and try again.");
    case "settings":
      return t("Chausar could not read or save the update preference.");
    case "invalid":
      return t("The update details could not be verified. Nothing was installed.");
    case "download":
      return t(
        "Chausar could not download or verify the update. Check your connection and check for updates again.",
      );
    case "install":
      return t("Chausar could not verify or install this update. Check again before retrying.");
    case "disabled":
      return t("This build uses manual updates.");
    case "windows":
      return t("Close the other Chausar windows and keep this one open.");
    case "control":
      return t("Finish computer control before restarting.");
    case "signin":
      return t("Finish or cancel sign-in before restarting.");
    case "working":
    case "sending":
      return t("Chausar is still working. Your update is ready when the work finishes.");
    case "unknown":
      return t("Chausar could not check for active work. Try again when the engine is available.");
    case "draft":
      return t(
        "A chat has a local file, an unsaved draft or a message awaiting confirmation. Review it before restarting.",
      );
    case "audio":
      return t("Finish recording or listening before restarting.");
    default:
      return t("Could not check for updates. Check your connection and try again.");
  }
}

function externalNotice(source: Status["external"]) {
  switch (source) {
    case "nix":
      return t(
        "Nix manages this copy. Update Chausar in the Nix profile or system configuration that installed it. Then quit and reopen Chausar to check the version here.",
      );
    case "package":
      return t(
        "Check for Chausar in your system’s package manager. After updating, quit and reopen Chausar to check the version here.",
      );
    case "read_only":
      return t(
        "Chausar can’t update this copy in its current location. Get an updated copy from the same source or ask your administrator.",
      );
    default:
      return t("This build uses manual updates.");
  }
}

/** A verified download belongs to the native process. Waiting belongs to this
 * visible screen only. Leaving it cancels waiting without losing the download. */
export function DesktopUpdates() {
  const invoke = updateBridge();
  const [status, setStatus] = useState<Status>();
  const [step, setPhase] = useState<Phase>("idle");
  const [problem, setProblem] = useState<unknown>();
  const [blockedInstall, setBlockedInstall] = useState<{ version: string; prepared: number }>();
  const enabled = !!status && canSelfUpdate(status);
  const version = enabled ? status.available : null;
  const prepared = enabled ? status.prepared : null;
  const sameBlockedInstall =
    blockedInstall?.version === version && blockedInstall?.prepared === prepared && !!blockedInstall;
  const phase = step === "waiting" && !sameBlockedInstall ? "idle" : step;
  const session = useRef<{ invoke: typeof invoke; open: boolean }>(undefined);
  const latest = useRef<Status>(undefined);
  const active = useRef(false);
  const reads = useRef(0);
  const refresh = useRef<() => void>(() => {});
  const refreshNeeded = useRef(false);
  const client = useQueryClient();
  const section = useRef<HTMLDivElement>(null);
  const fromMenu = useUpdateMenuRequest();
  const stopFollowing = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => stopFollowing.current?.(), []);
  useEffect(() => {
    if (!invoke) return;
    const mounted = { invoke, open: true };
    session.current = mounted;
    const read = () => {
      if (!mounted.open) return;
      const readId = ++reads.current;
      if (active.current) {
        refreshNeeded.current = true;
        return;
      }
      refreshNeeded.current = false;
      invoke("desktop_update", { action: "status" })
        .then((result) => {
          if (!mounted.open || readId !== reads.current || active.current) return;
          if (typeof result?.current !== "string" || typeof result.enabled !== "boolean") return;
          if (!canSelfUpdate(result) || result.current !== latest.current?.current) {
            setPhase("idle");
            setProblem(undefined);
            setBlockedInstall(undefined);
          }
          latest.current = result;
          setStatus(result);
        })
        .catch(() => {
          /* Older shells have no update controls. */
        });
    };
    refresh.current = read;
    const stop = watchUpdates(read);
    return () => {
      mounted.open = false;
      stop();
    };
  }, [invoke]);

  const request = useCallback(
    async (args: Request, automatic = false) => {
      const mounted = session.current;
      if (!invoke || !mounted?.open || mounted.invoke !== invoke || active.current) return;
      active.current = true;
      ++reads.current;
      try {
        if (args.action === "install") {
          if (document.hidden) throw "windows";
          if (hasVolatileDraft()) throw "draft";
          if (audioActive()) throw "audio";
          if (client.isMutating()) throw "working";
        }
        setProblem(undefined);
        if (args.action !== "status") setPhase(args.action);
        const next = await invoke("desktop_update", args);
        if (!mounted.open) return;
        latest.current = next;
        setStatus(next);
        if (args.action === "install" && !next.restart_later) setPhase("restart");
        else if (args.action === "check" && !next.available) setPhase("current");
        else setPhase("idle");
      } catch (e) {
        if (!mounted.open) return;
        refreshNeeded.current = true;
        if (args.action === "install" && (e === "working" || e === "sending")) {
          setBlockedInstall({ version: args.version, prepared: args.prepared });
        }
        setProblem(e);
        setPhase(automatic && (e === "working" || e === "sending") ? "waiting" : "idle");
      } finally {
        active.current = false;
        if (refreshNeeded.current) refresh.current();
      }
    },
    [client, invoke],
  );

  useEffect(() => {
    if (phase !== "waiting" || !version || prepared == null) return;
    const stop = () => {
      if (document.hidden) setPhase("idle");
    };
    document.addEventListener("visibilitychange", stop);
    const id = window.setInterval(() => {
      void request({ action: "install", version, prepared }, true);
    }, 8000);
    return () => {
      window.clearInterval(id);
      document.removeEventListener("visibilitychange", stop);
    };
  }, [version, prepared, phase, request]);
  useEffect(() => {
    if (!fromMenu || !status) return;
    const frame = requestAnimationFrame(() => {
      if (!section.current || !takeUpdateMenuRequest()) return;
      stopFollowing.current?.();
      stopFollowing.current = followSetting(section.current);
      // A menu check never advances an existing offer or pending installation.
      if (
        canSelfUpdate(status) &&
        !status.downloading &&
        !status.available &&
        status.prepared == null &&
        !status.restart_later &&
        !document.hidden &&
        (phase === "idle" || phase === "current")
      ) {
        void request({ action: "check" });
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [fromMenu, status, phase, request]);
  if (!invoke || !status) return null;
  const ready = !!version && prepared != null;
  const waiting = phase === "waiting";
  const busy =
    phase === "check" ||
    phase === "download" ||
    phase === "install" ||
    phase === "discard" ||
    phase === "automatic_checks";
  const workProblem = problem === "working" || problem === "sending";
  const isWork = workProblem && sameBlockedInstall;
  const visibleProblem = workProblem && !isWork ? undefined : problem;
  const consent = status.automatic_checks;
  async function update() {
    if (!version) return request({ action: "check" });
    if (prepared == null) {
      const offer = status?.offer;
      return request({ action: "download", version, ...(offer == null ? {} : { offer }) });
    }
    const yes = await confirm({
      title: t("Install Chausar {version}?", { version }),
      about: t(
        "Close other windows and save your work. Chausar checks for active work before it installs and restarts.",
      ),
      action: t("Install and restart"),
    });
    // A status refresh may have withdrawn this download while the dialog was open.
    const current = latest.current;
    if (
      yes &&
      current &&
      canSelfUpdate(current) &&
      current.available === version &&
      current.prepared === prepared &&
      current.current === status?.current
    )
      await request({ action: "install", version, prepared });
  }
  function notice(s: Status) {
    if (!canSelfUpdate(s)) return externalNotice(s.external);
    if (phase === "restart") return t("Restarting Chausar…");
    if (s.restart_later) return t("Update installed. Quit and reopen Chausar when you finish working.");
    if (waiting)
      return t("Waiting for work to finish. Chausar will install and restart while this screen stays open.");
    if (visibleProblem != null) return message(visibleProblem);
    switch (phase) {
      case "check":
        return t("Checking for updates…");
      case "current":
        if (!version) return t("Chausar is up to date.");
        break;
      case "download":
        return t("Downloading and verifying the update…");
      case "install":
        return t("Checking for active work before installation…");
      case "discard":
        return t("Removing the download…");
    }
    if (s.downloading) return t("Downloading and verifying the update in the background…");
    if (version) {
      return ready
        ? t("Version {version} is verified and ready.", { version })
        : t("Version {version} is available.", { version });
    }
    if (consent?.on && s.launch_failed)
      return t("The last automatic check failed. Check your connection and try again here.");
    return consent?.on ? t("Automatic update checks are on.") : t("Chausar checks only when you ask.");
  }
  const failed = enabled && visibleProblem != null && !isWork && !waiting;
  return (
    <SettingTarget name="app-updates" className="mb-10 last:mb-0">
      <Section title={t("App updates")}>
        <div
          ref={section}
          tabIndex={-1}
          role="group"
          aria-label={t("App updates")}
          className="flex flex-wrap items-center justify-between gap-3 pt-2"
        >
          <div className="min-w-0 flex-1 basis-52 wrap-anywhere">
            <p className="font-medium">{t("Chausar {version}", { version: status.current })}</p>
            <p
              className={failed ? "text-sm text-fail" : "text-sm text-fg2"}
              role={failed ? "alert" : "status"}
            >
              {notice(status)}
            </p>
            {!enabled && (!status.external || status.external === "manual") && (
              <p className="text-sm text-fg2">
                {t(
                  "Get the latest version from the same place you got Chausar. Quit and reopen it to check the version here.",
                )}
              </p>
            )}
            {ready && !busy && !waiting && !status.restart_later && (
              <p className="text-sm text-fg2">
                {t(
                  "This download stays here until you quit Chausar. If you quit before installing, check for updates again when you reopen it.",
                )}
              </p>
            )}
          </div>
          {enabled && !status.restart_later && phase !== "restart" && (
            <div className="flex flex-wrap gap-2">
              {waiting ? (
                <Button
                  size="sm"
                  onClick={() => {
                    setProblem(undefined);
                    setPhase("idle");
                  }}
                >
                  {t("Stop waiting")}
                </Button>
              ) : (
                <>
                  {ready && (
                    <Button
                      kind="ghost"
                      size="sm"
                      disabled={busy}
                      onClick={() => request({ action: "discard", version, prepared })}
                    >
                      {t("Remove download")}
                    </Button>
                  )}
                  {ready && isWork && (
                    <Button size="sm" disabled={busy} onClick={() => setPhase("waiting")}>
                      {t("Restart when work finishes")}
                    </Button>
                  )}
                  <Button size="sm" busy={busy} disabled={status.downloading} onClick={update}>
                    {ready ? t("Install update") : version ? t("Download update") : t("Check for updates")}
                  </Button>
                </>
              )}
            </div>
          )}
        </div>
        {enabled && consent && (
          <div className="mt-4 border-t border-line pt-4">
            <Switch
              label={t("Check for updates at launch")}
              hint={
                typeof consent.download === "boolean"
                  ? t(
                      "Starting next time you open Chausar, this device can check the signed release channel once a day. You choose when to install.",
                    )
                  : t(
                      "Starting next time you open Chausar, this device can check the signed release channel once a day. You choose when to download and install.",
                    )
              }
              checked={consent.on}
              disabled={busy || waiting || phase === "restart"}
              onChange={(on) =>
                request({ action: "automatic_checks", consent: { on, revision: consent.revision } })
              }
            />
            {consent.on && typeof consent.download === "boolean" && (
              <div className="mt-4">
                <Switch
                  label={t("Download updates in the background")}
                  hint={t(
                    "Downloads signed updates up to 256 MiB during the daily launch check. They stay in memory while Chausar is open. You review and install them yourself. Turn this off to stop a download. Manual downloads remain available.",
                  )}
                  checked={consent.download}
                  disabled={busy || waiting || phase === "restart"}
                  onChange={(download) =>
                    request({
                      action: "automatic_checks",
                      consent: { on: true, revision: consent.revision, download },
                    })
                  }
                />
              </div>
            )}
          </div>
        )}
        {enabled && consent === null && (
          <p className="mt-4 text-sm text-fail" role="alert">
            {message("settings")}
          </p>
        )}
      </Section>
    </SettingTarget>
  );
}

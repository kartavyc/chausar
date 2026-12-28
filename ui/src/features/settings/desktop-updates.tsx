import { useCallback, useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { t } from "@/i18n";
import { takeUpdateMenuRequest, useUpdateMenuRequest } from "@/shell/desktop-menu";
import { Button, Section, confirm } from "@/kit";
import { hasVolatileDraft } from "@/features/chat/drafts";
import { audioActive } from "@/features/chat/voice";
import { SettingTarget } from "./target";

type Status = {
  current: string;
  enabled: boolean;
  available: string | null;
  prepared: number | null;
  restart_later: boolean;
};
type Request =
  | { action: "status" | "check" }
  | { action: "download"; version: string }
  | { action: "install" | "discard"; version: string; prepared: number };
type Shell = { core?: { invoke: (command: "desktop_update", args: Request) => Promise<Status> } };
type Phase = "idle" | "current" | "check" | "download" | "install" | "discard" | "restart" | "waiting";

function message(error: unknown) {
  switch (error) {
    case "busy":
      return t("Another window is checking or installing an update. Try again shortly.");
    case "changed":
      return t("The update changed. Check again to review the new version.");
    case "invalid":
      return t("The update details could not be verified. Nothing was installed.");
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

/** A verified download belongs to the native process. Waiting belongs to this
 * visible screen only. Leaving it cancels waiting without losing the download. */
export function DesktopUpdates() {
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [status, setStatus] = useState<Status>();
  const [phase, setPhase] = useState<Phase>("idle");
  const [problem, setProblem] = useState<unknown>();
  const live = useRef(false);
  const active = useRef(false);
  const client = useQueryClient();
  const section = useRef<HTMLDivElement>(null);
  const fromMenu = useUpdateMenuRequest();
  useEffect(() => {
    if (!invoke) return;
    live.current = true;
    let closed = false;
    invoke("desktop_update", { action: "status" })
      .then((result) => {
        if (!closed && typeof result?.current === "string" && typeof result.enabled === "boolean")
          setStatus(result);
      })
      .catch(() => {
        /* Older shells have no update controls. */
      });
    return () => {
      closed = true;
      live.current = false;
    };
  }, [invoke]);

  const request = useCallback(
    async (args: Request, automatic = false) => {
      if (!invoke || active.current || !live.current) return;
      active.current = true;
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
        if (!live.current) return;
        setStatus(next);
        if (args.action === "install" && !next.restart_later) setPhase("restart");
        else if (args.action === "check" && !next.available) setPhase("current");
        else setPhase("idle");
      } catch (e) {
        if (!live.current) return;
        if (e === "changed" || e === "install" || e === "busy") {
          const current = await invoke("desktop_update", { action: "status" }).catch(() => null);
          if (!live.current) return;
          setStatus((old) => current ?? (old ? { ...old, available: null, prepared: null } : old));
        }
        setProblem(e);
        setPhase(automatic && (e === "working" || e === "sending") ? "waiting" : "idle");
      } finally {
        active.current = false;
      }
    },
    [client, invoke],
  );

  useEffect(() => {
    const version = status?.available;
    const prepared = status?.prepared;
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
  }, [status, phase, request]);
  useEffect(() => {
    if (!fromMenu || !status) return;
    const frame = requestAnimationFrame(() => {
      if (!section.current || !takeUpdateMenuRequest()) return;
      section.current.focus({ preventScroll: true });
      section.current.scrollIntoView({ block: "center" });
      // A menu check never advances an existing offer or pending installation.
      if (
        status.enabled &&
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
  const version = status.available;
  const prepared = status.prepared;
  const ready = !!version && prepared != null;
  const waiting = phase === "waiting";
  const busy = phase === "check" || phase === "download" || phase === "install" || phase === "discard";
  const isWork = problem === "working" || problem === "sending";
  async function update() {
    if (!version) return request({ action: "check" });
    if (prepared == null) return request({ action: "download", version });
    const yes = await confirm({
      title: t("Install Chausar {version}?", { version }),
      about: t(
        "Close other windows and save your work. Chausar checks for active work before it installs and restarts.",
      ),
      action: t("Install and restart"),
    });
    if (yes) await request({ action: "install", version, prepared });
  }
  function notice(s: Status) {
    if (!s.enabled) return t("This build uses manual updates.");
    if (s.restart_later) return t("Update installed. Quit and reopen Chausar when you finish working.");
    if (waiting)
      return t("Waiting for work to finish. Chausar will install and restart while this screen stays open.");
    if (problem != null) return message(problem);
    switch (phase) {
      case "check":
        return t("Checking for updates…");
      case "current":
        return t("Chausar is up to date.");
      case "download":
        return t("Downloading and verifying the update…");
      case "restart":
        return t("Restarting Chausar…");
      case "install":
        return t("Checking for active work before installation…");
      case "discard":
        return t("Removing the download…");
      default:
        return version
          ? ready
            ? t("Version {version} is verified and ready.", { version })
            : t("Version {version} is available.", { version })
          : t("Chausar checks only when you ask.");
    }
  }
  const failed = problem != null && !isWork && !waiting;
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
          </div>
          {status.enabled && !status.restart_later && phase !== "restart" && (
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
                  <Button size="sm" busy={busy} onClick={update}>
                    {ready ? t("Install update") : version ? t("Download update") : t("Check for updates")}
                  </Button>
                </>
              )}
            </div>
          )}
        </div>
      </Section>
    </SettingTarget>
  );
}

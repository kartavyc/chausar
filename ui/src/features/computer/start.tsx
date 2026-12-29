import { ArrowUpRight, Monitor, RefreshCw, Settings2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { asError, EngineError, useCall, useCurrentServer, useHasAll, useOp } from "@/engine";
import type { ComputerTask } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Load, Select, Textarea, useStore } from "@/kit";
import { useComputerSessions } from "./session";
import { useAccess, useOpenApps } from "./access";
import { useWindowReview } from "./window-review";
import { StopShortcut } from "./shortcut";
import { controlPermissionIssue, screenPermissionIssue } from "./permissions";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { useStartChat } from "@/features/chat/send";
import { draftStore, useDraftKey, type DraftStore } from "@/features/chat/drafts";

const settings = "/settings/computer";

/** Starting a task never changes the workspace's saved permissions. */
export function UseComputer() {
  const allowed = useOwner();
  const role = useComputerSessions().data?.view_role;
  const supported = useHasAll([
    "computer.apps",
    "computer.start_task",
    "computer.status",
    "computer.allow_app",
    "computer.stop",
    "conversations.create",
  ]);
  const [open, setOpen] = useState(false);
  if (!supported || !allowed || (role && role !== "host")) return null;
  return (
    <>
      <Button icon={Monitor} onClick={() => setOpen(true)}>
        {t("Use computer")}
      </Button>
      {open && <Start onClose={() => setOpen(false)} />}
    </>
  );
}

export type Selection = Pick<ComputerTask, "pid" | "instance" | "revision">;

type Chat = {
  draft: DraftStore;
  recipient: string;
  issue: string | null;
  check: () => Promise<boolean>;
  send: (selection: Selection) => Promise<void>;
};

export function Start({ onClose, chat }: { onClose: () => void; chat?: Chat }) {
  const host = useCurrentServer();
  const status = useAccess();
  const active = useComputerSessions().data?.active[0];
  const idle =
    !active &&
    !status.isError &&
    status.isFetchedAfterMount &&
    status.data?.state === "idle" &&
    status.data.shared === false &&
    status.data.permissions.control;
  const apps = useOpenApps(!!idle);
  const providers = useOp("providers.list", {});
  const start = useStartChat();
  const call = useCall();
  const home = useStore(draftStore(useDraftKey("home")));
  const key = useDraftKey("computer");
  const draft = chat?.draft ?? draftStore(key);
  const text = useStore(draft, (d) => d.text);
  const [picked, pick] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, fail] = useState<EngineError>();
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const options = (idle && apps.isFetchedAfterMount ? (apps.data ?? []) : []).filter(
    (a) => a.allowed && !a.blocked && !!a.instance,
  );
  const identity = (a: (typeof options)[number]) => JSON.stringify([a.key, a.pid, a.instance]);
  const first = options.length === 1 ? identity(options[0]!) : undefined;
  // Once a destination has been shown it must not follow a changing window list.
  if (first && picked === undefined) pick(first);
  const target = options.find((a) => identity(a) === picked);
  const review = useWindowReview(
    target?.instance ?? undefined,
    status.data?.revision,
    !!idle && !!status.data?.permissions.screen && status.data.permissions.platform === "macos",
  );
  const send = async () => {
    if (busy || !target?.instance || !review.instance || !review.current() || !text.trim() || chat?.issue)
      return;
    const before = draft.get();
    if (before.text !== text) return;
    setBusy(true);
    fail(undefined);
    try {
      // Never silently retarget a reopened app, or send a window title or app label as an instruction.
      const [now, sessionsOk] = await Promise.all([call("computer.status", {}), chat ? chat.check() : true]);
      if (!mounted.current) return;
      if (chat && !sessionsOk) {
        throw new EngineError({
          code: "conflict",
          message: t("The chat, agent or draft changed. Review the task before sending."),
        });
      }
      const safe =
        now.shared === false &&
        now.state === "idle" &&
        now.permissions.control &&
        now.revision === status.data?.revision;
      const windows = safe ? await call("computer.apps", {}) : [];
      if (!mounted.current) return;
      if (
        draft.get() !== before ||
        !review.current() ||
        (review.only && !now.permissions.screen) ||
        !safe ||
        !windows.some((a) => identity(a) === identity(target) && a.allowed && !a.blocked)
      ) {
        void status.refetch();
        if (safe) void apps.refetch();
        throw new EngineError({
          code: "conflict",
          message:
            controlPermissionIssue(now.permissions) ?? t("Access changed. Check the app and try again."),
        });
      }
      const selection = { pid: target.pid, instance: review.instance, revision: now.revision };
      if (chat) {
        await chat.send(selection);
        if (mounted.current) onClose();
        return;
      }
      await start({
        text: text.trim(),
        computer: selection,
        files: [],
        to: [],
        choice: home.choice ?? undefined,
      });
      draft.set((d) => (d.text === text ? { ...d, text: "" } : d));
    } catch (e) {
      if (review.only) review.invalidate();
      fail(asError(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
      title={t("Use computer")}
      about={t("Tasks run on {computer}. Only apps you allow in Settings are available.", {
        computer:
          host.name === "This computer" &&
          /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(host.url).hostname)
            ? t("this computer")
            : new URL(host.url).host,
      })}
    >
      <Load query={status}>
        {(s) => {
          const issue =
            s.state === "stopped"
              ? t("Computer control is stopped. Allow it again in Settings.")
              : s.shared !== false
                ? t(
                    "A teammate or an unused invitation can open this workspace. Start computer tasks in an unshared workspace.",
                  )
                : active && s.state === "idle"
                  ? t("Computer in use in {workspace}", { workspace: active.workspace })
                  : s.state === "person"
                    ? t("You have control. Hand it back or stop the task in Settings.")
                    : s.state === "agent"
                      ? t("An agent is already using this computer.")
                      : controlPermissionIssue(s.permissions);
          const screenIssue = screenPermissionIssue(s.permissions);
          return (
            <div className="space-y-4">
              {issue ? (
                <p>{issue}</p>
              ) : (
                <Load query={providers}>
                  {(list) =>
                    !list.some((p) => p.connected) ? (
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span>{t("Choose which AI does the work first.")}</span>
                        <Button kind="primary" onClick={() => go("/settings/ai")}>
                          {t("Choose an AI")}
                        </Button>
                      </div>
                    ) : (
                      <>
                        <div className="flex items-end gap-2">
                          <div className="min-w-0 flex-1">
                            <Load query={apps}>
                              {() =>
                                options.length ? (
                                  <Field label={t("App to use")}>
                                    <Select
                                      disabled={busy}
                                      value={target ? identity(target) : null}
                                      options={options.map((a) => ({
                                        value: identity(a),
                                        label: a.name,
                                        hint: a.bundle_id ?? undefined,
                                      }))}
                                      onChange={(v) => {
                                        fail(undefined);
                                        pick(v);
                                      }}
                                    />
                                  </Field>
                                ) : (
                                  <p>
                                    {t("Open the app you want to use, allow it in Settings, then refresh.")}
                                  </p>
                                )
                              }
                            </Load>
                          </div>
                          <IconButton
                            label={t("Refresh open apps")}
                            icon={RefreshCw}
                            disabled={!idle || busy || apps.isFetching}
                            onClick={() => {
                              fail(undefined);
                              void apps.refetch();
                            }}
                          />
                        </div>
                        {review.panel(busy)}
                        {!review.only &&
                          target &&
                          (options.length > 1 || Object.keys(s.allowed_apps ?? {}).length > 1) && (
                            <p className="text-sm text-fg2">
                              {t(
                                "This task can use only the selected app. If you reopen it, start a new task.",
                              )}
                            </p>
                          )}
                        <Field
                          label={
                            chat
                              ? t("What should {name} do?", { name: chat.recipient })
                              : t("What should Chausar do?")
                          }
                        >
                          <Textarea
                            value={text}
                            disabled={busy}
                            onChange={(e) => draft.set((d) => ({ ...d, text: e.target.value }))}
                            placeholder={t("Summarise the open document and list the next steps.")}
                          />
                        </Field>
                        {chat &&
                          (chat.issue ? (
                            <p role="alert" className="text-sm text-fail">
                              {chat.issue}
                            </p>
                          ) : review.only ? null : (
                            <p key="scope" className="text-sm text-fg2">
                              {t(
                                "Edits stay in this chat’s draft. Sending limits computer control to the selected app.",
                              )}
                            </p>
                          ))}
                        {s.stop_shortcut && (
                          <p className="text-sm text-fg2">
                            {t("To stop at once from any app, press")}{" "}
                            <StopShortcut combo={s.stop_shortcut} platform={s.permissions.platform} />
                          </p>
                        )}
                        {screenIssue && <p className="text-sm text-fg2">{screenIssue}</p>}
                      </>
                    )
                  }
                </Load>
              )}
              {error && <ErrorNote error={error} />}
              <div className="flex flex-wrap justify-between gap-2 narrow:[&>button:last-child]:grow">
                <Button
                  kind={chat ? "ghost" : undefined}
                  icon={Settings2}
                  disabled={busy}
                  onClick={() => go(settings)}
                >
                  {t("Computer settings")}
                </Button>
                {chat && (
                  <Button kind="ghost" disabled={busy} onClick={onClose}>
                    {t("Keep draft")}
                  </Button>
                )}
                {idle && providers.data?.some((p) => p.connected) && options.length > 0 && (
                  <Button
                    kind="primary"
                    icon={ArrowUpRight}
                    busy={busy}
                    disabled={
                      !!chat?.issue ||
                      review.blocked ||
                      !target ||
                      !text.trim() ||
                      apps.isFetching ||
                      apps.isError ||
                      status.isError
                    }
                    onClick={() => void send()}
                  >
                    {review.only
                      ? t("Send window question")
                      : chat
                        ? t("Send to {name}", { name: chat.recipient })
                        : t("Start in chat")}
                  </Button>
                )}
              </div>
            </div>
          );
        }}
      </Load>
    </Dialog>
  );
}

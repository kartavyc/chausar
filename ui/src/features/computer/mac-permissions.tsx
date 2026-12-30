import { useRef, useState } from "react";
import { Eye, MousePointer2, RefreshCw, Settings } from "lucide-react";
import { useAction, useCurrentServer, useHas, useOp, useStatus } from "@/engine";
import { isOwnComputer } from "@/engine/servers";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, cx, Dialog, IconButton, Section, Status } from "@/kit";
import type { useAccess } from "./access";
import { macPermission, macSteps, type MacStep } from "./permissions";
import type { useComputerSessions } from "./session";

type Props = {
  status: ReturnType<typeof useAccess>;
  sessions?: ReturnType<typeof useComputerSessions>;
};

function label(step: MacStep) {
  return step === "accessibility" ? t("Control apps") : t("See the screen");
}

function Result({ state }: { state: ReturnType<typeof macPermission> | "checking" }) {
  switch (state) {
    case "checking":
      return <Status tone="working">{t("Checking")}</Status>;
    case "allowed":
      return <Status tone="done">{t("Allowed")}</Status>;
    case "unknown":
      return <Status tone="quiet">{t("Unknown")}</Status>;
    case "unavailable":
      return <Status tone="quiet">{t("Unavailable")}</Status>;
    default:
      return <Status tone="needs">{t("Not allowed yet")}</Status>;
  }
}

export function MacPermissions({ status, sessions }: Props) {
  const [step, select] = useState<MacStep>();
  const trigger = useRef<HTMLButtonElement>(null);
  const retry = useRef<HTMLButtonElement>(null);
  const choice = useRef<HTMLButtonElement>(null);
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const server = useCurrentServer();
  const online = useStatus().state === "online";
  const local = isOwnComputer(server.url) && me.data?.host_owner === true && me.data.role === "owner";
  const checking = online && (status.isFetching || me.isFetching || !!sessions?.isFetching);
  const fresh =
    online && !checking && status.isFetchedAfterMount && !status.error && !me.error && !sessions?.error;
  const permissions = fresh && local ? status.data?.permissions : undefined;
  const available = useHas("computer.open_settings");
  const open = useAction("computer.open_settings", { quiet: true });
  const check = () => {
    if (me.error) void me.refetch();
    void sessions?.refetch();
    void status.refetch();
  };
  const result = (id: MacStep) => <Result state={checking ? "checking" : macPermission(permissions, id)} />;
  const session = permissions?.guidance.find((g) => g.permission === "session");
  const issue = !online
    ? t("Reconnect to check Mac permissions.")
    : checking
      ? null
      : !fresh || me.data?.host_owner == null
        ? t("Chausar couldn’t check permissions. Try again.")
        : !local
          ? t("Open Computer control in Chausar on the Mac running your workspace.")
          : session && said(session.steps);

  const current = step && macPermission(permissions, step);
  const missing = current === "linked" || current === "manual";
  const both = macSteps.every((id) => macPermission(permissions, id) === "allowed");
  const title = t("Mac permissions");

  return (
    <Section
      title={title}
      aside={
        <IconButton
          label={t("Check permissions again")}
          icon={RefreshCw}
          disabled={!online || checking}
          onClick={check}
        />
      }
    >
      <div className="divide-y divide-line" aria-live="polite">
        {macSteps.map((id) => (
          <div key={id} className="flex flex-wrap items-center justify-between gap-2 py-2">
            <span>{label(id)}</span>
            {result(id)}
          </div>
        ))}
      </div>
      {issue && (
        <p role="status" className="my-2 text-sm text-fg2">
          {issue}
        </p>
      )}
      <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
        <Button
          ref={trigger}
          size="sm"
          aria-haspopup="dialog"
          onClick={() => {
            if (!open.isPending) open.reset();
            const last = status.data?.permissions;
            select(last?.control && !last.screen ? "screen_recording" : "accessibility");
            if (online) check();
          }}
        >
          {t("Mac permission guide")}
        </Button>
        {permissions && !permissions.verified && (
          <span className="text-sm text-mute">{t("{platform}, not yet tested", { platform: "macOS" })}</span>
        )}
      </div>
      {step && (
        <Dialog
          open
          title={title}
          returnTo={trigger}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            choice.current?.focus();
          }}
          onOpenChange={(value) => {
            if (!value) select(undefined);
          }}
          about={t("Choose what you need. This guide won’t start a task or give an agent control.")}
          actions={
            <>
              <Button ref={retry} busy={checking} disabled={!online} icon={RefreshCw} onClick={check}>
                {t("Check again")}
              </Button>
              <Button kind={both ? "primary" : "plain"} onClick={() => select(undefined)}>
                {t("Done")}
              </Button>
            </>
          }
        >
          <div className="space-y-2">
            {macSteps.map((id) => {
              const Icon = id === "accessibility" ? MousePointer2 : Eye;
              return (
                <button
                  key={id}
                  ref={id === step ? choice : undefined}
                  type="button"
                  aria-pressed={step === id}
                  onClick={() => {
                    if (id !== step && open.isError) open.reset();
                    select(id);
                  }}
                  className={cx(
                    "flex w-full items-start gap-3 rounded-lg border p-3 text-left",
                    step === id ? "border-line-strong bg-inner" : "border-transparent hover:bg-hover",
                  )}
                >
                  <Icon aria-hidden size={17} className="mt-0.5 shrink-0 text-fg2" />
                  <span className="min-w-0 flex-1">
                    <span className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 font-medium">
                      {label(id)}
                      {result(id)}
                    </span>
                    <span className="mt-1 block text-sm text-fg2">
                      {id === "accessibility"
                        ? t(
                            "Accessibility lets Chausar read buttons and text, click and type in apps you allow.",
                          )
                        : t(
                            "Screen recording lets Chausar take pictures of your screen. It can’t click or type with this permission alone.",
                          )}
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
          <div role="status" className="mt-3 space-y-2 border-t border-line pt-3">
            {issue ? (
              <p>{issue}</p>
            ) : checking ? (
              <p>{t("Checking")}</p>
            ) : both ? (
              <p>{t("Both Mac permissions are on. You decide separately which apps agents may use.")}</p>
            ) : current === "allowed" ? (
              <p>
                {step === "accessibility"
                  ? t("Accessibility is on. You can leave screen recording off if you don’t need pictures.")
                  : t(
                      "Screen recording is allowed. Window pictures also need Accessibility to check for private fields.",
                    )}
              </p>
            ) : missing ? (
              <Instructions step={step} />
            ) : (
              <p>{t("Chausar couldn’t check permissions. Try again.")}</p>
            )}
          </div>
          {missing && open.isError && open.variables?.permission === step && (
            <p role="alert" className="mt-3 text-sm text-fail">
              {t("Couldn’t open System Settings. Follow the steps above or try again.")}
            </p>
          )}
          {current === "linked" && available && (
            <Button
              className="mt-3"
              icon={Settings}
              kind="primary"
              busy={open.isPending}
              onClick={() => {
                // This button can disappear on return. Keep focus on a stable control.
                retry.current?.focus();
                open.mutate({ permission: step }, { onError: check });
              }}
            >
              {t("Open System Settings")}
            </Button>
          )}
        </Dialog>
      )}
    </Section>
  );
}

function Instructions({ step }: { step: MacStep }) {
  return (
    <>
      <h3 className="font-semibold">
        {step === "accessibility" ? t("Accessibility") : t("Screen & System Audio Recording")}
      </h3>
      <ol className="list-decimal space-y-1.5 pl-5 text-sm">
        <li>{t("In System Settings, open Privacy & Security.")}</li>
        <li>
          {step === "accessibility"
            ? t(
                "Choose Accessibility and turn on Chausar. On macOS 27, look for System & App Protection Override.",
              )
            : t("Choose Screen & System Audio Recording and turn on Chausar.")}
        </li>
        <li>{t("Come back here to check automatically, or choose Check again.")}</li>
      </ol>
      <p className="text-sm text-fg2">
        {step === "accessibility"
          ? t("Already on after an update? Try switching Chausar off and on again.")
          : t("If the change hasn’t taken effect, quit and reopen Chausar.")}
      </p>
    </>
  );
}

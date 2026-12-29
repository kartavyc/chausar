import { taskFor } from "./app-tasks";
import { useLayoutEffect, useRef, useState } from "react";
import { useCall, useWorkspace } from "@/engine";
import { ToolSelection } from "@/features/connections/tool-selection";
import { cleanText } from "@/features/agents/names";
import {
  canReviewStartup,
  previousStartupFailure,
  startupRecovery,
} from "@/features/connections/startup-recovery";
import { t } from "@/i18n";
import { useSetupPolicy } from "./app-setup-policy";
import { Button, Dialog, ErrorNote, Field, Input, Select, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { localAccounts, type LocalAccount } from "./app-catalog";
import {
  AccountNotice,
  endedReview,
  RemoveAccount,
  useAccountActions,
  type AccountActions,
} from "./app-account-actions";
import { AppChat } from "./app-chat";
import { serviceNeeds } from "./app-service-needs";
import {
  buildLocalTransport,
  formatProgramArgs,
  packageLauncher,
  sameLocalTransport,
  type LocalTransport,
  type LocalProgramPlan,
  type LocalTransportProblem,
} from "./app-service-programs";
import { matchesProgram, programOrigin } from "./app-service-routes";
import { categoryNames, taskSuggestion, type Service } from "./app-services-index";

type ReviewedProgram = Pick<LocalTransport, "command" | "args" | "cwd">;

function reviewedProgram({ command, args, cwd }: LocalTransport): ReviewedProgram {
  return { command, args, cwd };
}

export function AppProgramReview({
  service,
  program,
  accounts,
  account,
  refreshing,
  unavailable = false,
  refresh,
  close,
  open = true,
  onManage,
}: {
  service: Service;
  program: LocalProgramPlan;
  accounts: LocalAccount[];
  account?: string;
  refreshing: boolean;
  unavailable?: boolean;
  refresh: () => void;
  close: () => void;
  open?: boolean;
  onManage?: (id: string) => void;
}) {
  const ws = useWorkspace();
  const actions = useAccountActions(open, refresh);
  const here = localAccounts(accounts, ws.id);
  const matches = here.filter((s) => (!account || s.id === account) && matchesProgram(program, s));
  const [chosen, setChosen] = useState(() => {
    const saved = matches.find((s) => s.id === account);
    return account ? { id: account, config: saved && reviewedProgram(saved.transport) } : undefined;
  });
  // Pin the exact command and argument boundaries the owner reviewed, never secret values.
  function choose(id: string, config: ReviewedProgram) {
    actions.reset();
    setChosen({ id, config });
  }
  const server = matches.find(
    (s) => s.id === chosen?.id && chosen.config && sameLocalTransport(s.transport, chosen.config),
  );
  const needs = serviceNeeds(service.id);
  const task = taskFor(service.name);
  const example = task ? t(task.example) : taskSuggestion(service.category);
  const show = (id: string) => {
    if (onManage) return onManage(id);
    close();
    openPanel("mcp", id);
  };
  if (endedReview(actions))
    return (
      <Dialog open={open} onOpenChange={(v) => !v && close()} title={service.name}>
        <AccountNotice actions={actions} close={close} />
      </Dialog>
    );
  return (
    <Dialog open={open} onOpenChange={(v) => !v && close()} title={service.name}>
      <div className="space-y-4">
        <div>
          <div className="font-medium">{t(categoryNames[service.category])}</div>
          {server ? (
            <div className="mt-1 break-all font-mono text-sm text-fg2" dir="ltr">
              <p>
                {t("Program")} · <bdi>{server.transport.command}</bdi>
              </p>
              <p>
                {t("Arguments")} · <bdi>{JSON.stringify(server.transport.args ?? [])}</bdi>
              </p>
            </div>
          ) : (
            program.packageName && (
              <p className="mt-1 break-all text-sm text-fg2">
                {t("Local server package · {name}", { name: program.packageName })}
              </p>
            )
          )}
          <p className="mt-1 wrap-anywhere text-sm">{t("Workspace · {name}", { name: ws.name })}</p>
        </div>
        {!server && (
          <div className="rounded-lg bg-wash p-3">
            <h3 className="mb-1 text-sm font-medium">{t("Try asking")}</h3>
            <p className="text-fg2">{example}</p>
          </div>
        )}
        {needs && <p>{needs}</p>}
        {!server && (
          <>
            <p className="text-sm text-fg2">
              {t(
                "A program runs on this computer with your own access. It can read your files and use anything you are signed in to. Add only a program you trust.",
              )}
            </p>
            <p className="text-sm text-fg2">
              {t("Adding saves the program settings to this workspace without downloading or running it.")}
            </p>
          </>
        )}
        {!unavailable && !account && matches.length > 0 && (
          <Field label={t("Saved program")}>
            <Select
              disabled={!!actions.busy || refreshing}
              value={server?.id ?? null}
              placeholder={t("Choose a saved program")}
              onChange={(id) => {
                const selected = matches.find((s) => s.id === id);
                if (selected) choose(id, reviewedProgram(selected.transport));
              }}
              options={matches.map((s) => ({
                value: s.id,
                label: cleanText(s.title) + " · " + s.id.slice(-6),
              }))}
            />
          </Field>
        )}
        {unavailable ? (
          <div className="space-y-2">
            <p role="alert">{t("Could not check your existing connections.")}</p>
            <Button onClick={refresh}>{t("Try again")}</Button>
          </div>
        ) : server ? (
          <LocalFollowThrough
            key={JSON.stringify([server.id, server.enabled, server.state, !!server.asking])}
            actions={actions}
            server={server}
            program={program}
            example={example}
            refresh={refresh}
            show={show}
            refreshing={refreshing}
          />
        ) : !chosen && !matches.length ? (
          <AppLocalSetup
            service={service}
            program={program}
            choose={choose}
            refresh={refresh}
            refreshing={refreshing}
          />
        ) : refreshing && chosen ? (
          <Waiting />
        ) : (
          chosen && <p role="alert">{t("The account changed. Review it in Connections.")}</p>
        )}
      </div>
    </Dialog>
  );
}

function problemMessage(problem: LocalTransportProblem) {
  switch (problem) {
    case "command":
      return t("Enter the full path to an installed program.");
    case "launcher":
      return t("Choose the installed server program. Package managers can download code when started.");
    case "private":
      return t("Keep keys in environment variables, never in arguments.");
    case "args":
      return t("Use simple words or a JSON list of strings. Put paths with spaces in the list.");
    case "cwd":
      return t("Enter a full working folder path or leave it blank.");
    case "env":
      return t("Enter each private value without spaces or line breaks.");
  }
}

type SetupProps = {
  service: Service;
  program: LocalProgramPlan;
  choose: (id: string, config: ReviewedProgram) => void;
  refresh: () => void;
  refreshing: boolean;
};

export function AppLocalSetup(props: SetupProps) {
  const policy = useSetupPolicy();
  return policy.notice ?? <ProgramForm {...props} refreshing={props.refreshing || policy.refreshing} />;
}

function ProgramForm({ service, program, choose, refresh, refreshing }: SetupProps) {
  const workspace = useWorkspace().id;
  const call = useCall();
  const command = useRef<HTMLInputElement>(null);
  const args = useRef<HTMLInputElement>(null);
  const cwd = useRef<HTMLInputElement>(null);
  const [duplicate, setDuplicate] = useState(false);
  const [problem, setProblem] = useState<LocalTransportProblem>();
  const [invalidField, setInvalidField] = useState<number>();
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const inputs = useRef<(HTMLInputElement | null)[]>([]);
  const live = useRef(false);
  const saving = useRef(false);
  useLayoutEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  const fixedEnv = Object.entries(program.env);

  async function save() {
    if (saving.current || refreshing) return;
    setDuplicate(false);
    setFailed(false);
    // Never put private keys in React state, mutation caches, URLs or retried requests.
    const built = buildLocalTransport(
      program,
      {
        command: command.current?.value ?? "",
        args: args.current?.value ?? "",
        cwd: cwd.current?.value ?? "",
      },
      inputs.current.map((el) => el?.value ?? ""),
    );
    if ("problem" in built) {
      setProblem(built.problem);
      if (built.problem === "env" && built.invalid !== undefined) {
        setInvalidField(built.invalid);
        inputs.current[built.invalid]?.focus();
      } else {
        setInvalidField(undefined);
        const input =
          built.problem === "cwd"
            ? cwd
            : built.problem === "args" || built.problem === "private"
              ? args
              : command;
        input.current?.focus();
      }
      return;
    }
    for (const input of inputs.current) if (input) input.value = "";
    saving.current = true;
    setBusy(true);
    setProblem(undefined);
    setInvalidField(undefined);
    try {
      const current = localAccounts(await call("mcp.list", {}), workspace);
      if (!live.current) return;
      if (
        current.some((s) => sameLocalTransport(s.transport, built.transport) || matchesProgram(program, s))
      ) {
        setDuplicate(true);
        return;
      }
      const saved = await call("mcp.add", {
        name: service.name,
        origin: programOrigin(program),
        transport: built.transport,
      });
      if (live.current) choose(saved.id, reviewedProgram(built.transport));
    } catch {
      if (live.current) setFailed(true);
    } finally {
      saving.current = false;
      if (live.current) {
        setBusy(false);
        refresh();
      }
    }
  }

  return (
    <div className="space-y-3">
      <Field
        label={t("Program")}
        hint={problemMessage("command")}
        error={problem === "command" || problem === "launcher" ? problemMessage(problem) : undefined}
      >
        <Input
          ref={command}
          dir="ltr"
          disabled={busy}
          autoComplete="off"
          spellCheck={false}
          onChange={() => setProblem(undefined)}
        />
      </Field>
      <Field
        label={t("Arguments")}
        optional
        hint={problemMessage("args")}
        error={problem === "args" || problem === "private" ? problemMessage(problem) : undefined}
      >
        <Input
          ref={args}
          dir="ltr"
          defaultValue={program.pathSuffix ? formatProgramArgs(program.args) : ""}
          onPaste={(e) => {
            // A single-line input would silently join separate lines into one argument.
            if (/[\r\n\0]/.test(e.clipboardData.getData("text"))) {
              e.preventDefault();
              setProblem("args");
            }
          }}
          disabled={busy}
          autoComplete="off"
          spellCheck={false}
          onChange={() => setProblem(undefined)}
        />
      </Field>
      <Field
        label={t("Working folder")}
        optional
        error={problem === "cwd" ? problemMessage("cwd") : undefined}
      >
        <Input
          ref={cwd}
          dir="ltr"
          disabled={busy}
          autoComplete="off"
          spellCheck={false}
          onChange={() => setProblem(undefined)}
        />
      </Field>
      {fixedEnv.length > 0 && (
        <p className="text-sm text-fg2">
          {t("Fixed environment values")}:{" "}
          <span className="font-mono break-all" dir="ltr">
            {fixedEnv.map(([k, v]) => `${k}=${v}`).join(", ")}
          </span>
        </p>
      )}
      {program.fields.length > 0 && (
        <>
          <p>{t("Enter a key issued by this provider only. Chausar keeps private values in the vault.")}</p>
          <p className="text-sm text-fg2">{t("Keep keys in environment variables, never in arguments.")}</p>
          {program.fields.map(({ env, label }, index) => (
            <Field
              key={env}
              label={
                label === "service_key" ? t("Service key ({env})", { env }) : t("API key ({env})", { env })
              }
            >
              <Input
                type="password"
                ref={(el) => {
                  inputs.current[index] = el;
                }}
                autoComplete="new-password"
                disabled={busy}
                spellCheck={false}
                aria-invalid={invalidField === index}
              />
            </Field>
          ))}
          {problem === "env" && <p role="alert">{problemMessage("env")}</p>}
        </>
      )}
      <Button kind="primary" busy={busy} disabled={refreshing} onClick={() => void save()}>
        {t("Add program")}
      </Button>
      {duplicate && <p role="alert">{t("This program is already saved. Review it in Connections.")}</p>}
      {failed && (
        <p role="alert">{t("Could not confirm the addition. Check Connections before trying again.")}</p>
      )}
    </div>
  );
}

function LocalFollowThrough({
  actions,
  server,
  program,
  example,
  refresh,
  show,
  refreshing,
}: {
  actions: AccountActions;
  server: LocalAccount;
  program: LocalProgramPlan;
  example: string;
  refresh: () => void;
  show: (id: string) => void;
  refreshing: boolean;
}) {
  const failed = actions.outcome?.id === server.id && actions.outcome.kind === "failed";
  const envKeys = new Set(Object.keys(server.transport.env ?? {}));
  const missingKey = program.fields.some((field) => !envKeys.has(field.env));
  const withdrawn = server.offered && (!server.offered.assigned || !server.offered.current);
  const launcher = packageLauncher(server.transport.command);
  const blocked = !server.enabled || !!server.asking || server.restricted || withdrawn || launcher;
  const ready =
    !blocked && !missingKey && !refreshing && !actions.busy && !failed && server.state === "ready";
  const failure =
    canReviewStartup(server) && server.state === "failed"
      ? (startupRecovery(server.last_error) ?? previousStartupFailure)
      : undefined;
  return (
    <div className="space-y-3 border-t border-line pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="min-w-0 wrap-anywhere font-medium">
          <bdi>{cleanText(server.title)}</bdi> · {server.id.slice(-6)} · {t("Local program")}
        </span>
        <Button size="sm" disabled={!!actions.busy} onClick={() => show(server.id)}>
          {t("Manage connection")}
        </Button>
      </div>
      {server.transport.cwd && (
        <p className="break-all text-sm text-fg2" dir="ltr">
          {t("Working folder")}: {server.transport.cwd}
        </p>
      )}
      {blocked ? (
        <p role="status">
          {server.restricted
            ? t("This tool server is unavailable under this workspace’s policy.")
            : withdrawn
              ? t("Offer withdrawn")
              : server.asking
                ? t("The account changed. Review it in Connections.")
                : !server.enabled
                  ? t("Switched off")
                  : t("This setup can download code when started. Review it in Connections.")}
        </p>
      ) : missingKey ? (
        <p role="status">
          {t("This service needs an access key. Review the saved connection before checking tools.")}
        </p>
      ) : (
        <>
          <details className="text-sm text-fg2">
            <summary className="cursor-pointer font-medium">{t("Try asking")}</summary>
            <p className="mt-1">{example}</p>
          </details>
          {failure && <ErrorNote error={failure} className="wrap-anywhere" />}
          <p className="text-sm text-fg2">
            {t("Checking starts this local program to ask for its tool list. It does not run tools.")}
          </p>
          <div className="flex flex-wrap gap-2">
            <Button
              kind={ready ? "plain" : "primary"}
              busy={actions.busy?.intent === "check"}
              disabled={refreshing || !!actions.busy}
              onClick={() => void actions.run(server, "check")}
            >
              {ready ? t("Check again") : t("Check tools")}
            </Button>
          </div>
          {failed && !failure && (
            <p role="alert">{t("Could not check tools. Review the program settings before trying again.")}</p>
          )}
          {!failed && !failure && (
            <ToolSelection
              s={server}
              disabled={!!actions.busy || refreshing}
              refresh={async () => refresh()}
            />
          )}
          {ready &&
            (server.tools.length ? (
              <AppChat server={server} example={example} />
            ) : (
              <p role="status">
                {server.withheld?.length
                  ? t("All listed tools are blocked. Choose tools to allow access.")
                  : t("No tools available for agents. Check the server to refresh its list.")}
              </p>
            ))}
        </>
      )}
      <RemoveAccount row={server} actions={actions} disabled={refreshing} />
    </div>
  );
}

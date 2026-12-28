import { useLayoutEffect, useRef, useState } from "react";
import { useAction, useCall, useHas, useOp, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import {
  canReviewStartup,
  previousStartupFailure,
  startupRecovery,
} from "@/features/connections/startup-recovery";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { localAccounts, type LocalAccount } from "./app-catalog";
import { AppChat } from "./app-chat";
import { serviceNeeds } from "./app-service-needs";
import {
  buildLocalTransport,
  formatProgramArgs,
  isUnpinnedRunner,
  parseProgramArgs,
  sameLocalTransport,
  type LocalProgramPlan,
  type LocalTransportProblem,
} from "./app-service-programs";
import { matchesProgram } from "./app-service-routes";
import { categoryNames, taskSuggestion, type Service } from "./app-services-index";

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
  const matches = accounts.filter((s) => matchesProgram(program, s));
  // Never follow a replacement by title or by command after the review opened.
  const [chosen, choose] = useState(account);
  const server = chosen ? accounts.find((s) => s.id === chosen) : undefined;
  const needs = serviceNeeds(service.id);
  const example = taskSuggestion(service.category);
  const show = (id: string) => {
    if (onManage) return onManage(id);
    close();
    openPanel("mcp", id);
  };
  const commandLine = server
    ? [server.transport.command, ...(server.transport.args ?? [])].join(" ")
    : [program.command, ...program.args].join(" ");
  return (
    <Dialog open={open} onOpenChange={(v) => !v && close()} title={service.name}>
      <div className="space-y-4">
        <div>
          <div className="font-medium">{t(categoryNames[service.category])}</div>
          <p className="mt-1 break-all font-mono text-sm text-fg2" dir="ltr">
            {commandLine}
          </p>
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
        {!unavailable && matches.length > 0 && (
          <Field label={t("Saved program")}>
            <Select
              value={server?.id ?? null}
              placeholder={t("Choose a saved program")}
              onChange={choose}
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
            server={server}
            program={program}
            example={example}
            refresh={refresh}
            show={show}
          />
        ) : !chosen && !matches.length ? (
          <AppLocalSetup
            service={service}
            program={program}
            choose={choose}
            refresh={refresh}
            refreshing={refreshing}
          />
        ) : refreshing ? (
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
      return t("Enter the program command.");
    case "tilde":
      return t("Enter the full path on this computer instead of ~.");
    case "args":
      return t("Enter a list of text values.");
    case "cwd":
      return t("Enter a full working folder path or leave it blank.");
    case "env":
      return t("Enter each private value without spaces or line breaks.");
  }
}

export function AppLocalSetup({
  service,
  program,
  choose,
  refresh,
  refreshing,
}: {
  service: Service;
  program: LocalProgramPlan;
  choose: (id: string) => void;
  refresh: () => void;
  refreshing: boolean;
}) {
  const workspace = useWorkspace().id;
  const call = useCall();
  const canReadPolicy = useHas("devices.team_integration_policy");
  const policy = useOp(
    "devices.team_integration_policy",
    {},
    {
      enabled: canReadPolicy,
      topics: ["devices", "mcp_servers"],
    },
  );
  const [command, setCommand] = useState(program.command);
  const [args, setArgs] = useState(() => formatProgramArgs(program.args));
  const [cwd, setCwd] = useState("");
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

  if (canReadPolicy && policy.error)
    return (
      <div role="alert">
        <p>{t("Could not check this workspace’s integration policy.")}</p>
        <Button onClick={() => void policy.refetch()}>{t("Try again")}</Button>
      </div>
    );
  // A workspace outside a saved team has a successful null policy.
  if (canReadPolicy && policy.isPending) return <Waiting />;
  if (policy.data?.allow_personal_integrations === false)
    return <p role="status">{t("Personal integrations are switched off for this team.")}</p>;

  const parsedArgs = parseProgramArgs(args);
  const unpinned = parsedArgs !== null && isUnpinnedRunner(command, parsedArgs);
  const fixedEnv = Object.entries(program.env);

  async function save() {
    if (saving.current || refreshing) return;
    // Never put private keys in React state, mutation caches, URLs or retried requests.
    const built = buildLocalTransport(
      program,
      { command, args, cwd },
      inputs.current.map((el) => el?.value ?? ""),
    );
    if ("problem" in built) {
      setProblem(built.problem);
      if (built.problem === "env" && built.invalid !== undefined) {
        setInvalidField(built.invalid);
        inputs.current[built.invalid]?.focus();
      } else {
        setInvalidField(undefined);
      }
      return;
    }
    for (const input of inputs.current) if (input) input.value = "";
    saving.current = true;
    setBusy(true);
    setFailed(false);
    setProblem(undefined);
    setInvalidField(undefined);
    try {
      const current = localAccounts(await call("mcp.list", {}), workspace);
      if (!live.current || current.some((s) => sameLocalTransport(s.transport, built.transport))) return;
      const saved = await call("mcp.add", {
        name: service.name,
        transport: built.transport,
      });
      if (live.current) choose(saved.id);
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
        hint={program.needsFullPath ? t("Enter the full path on this computer instead of ~.") : undefined}
        error={problem === "command" || problem === "tilde" ? problemMessage(problem) : undefined}
      >
        <Input
          value={command}
          disabled={busy}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => {
            setCommand(e.target.value);
            if (problem === "command" || problem === "tilde") setProblem(undefined);
          }}
        />
      </Field>
      <Field
        label={t("Arguments")}
        optional
        hint={t("Separate with spaces or use a JSON list for arguments with spaces.")}
        error={problem === "args" || !parsedArgs ? t("Enter a list of text values.") : undefined}
      >
        <Input
          value={args}
          disabled={busy}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => {
            setArgs(e.target.value);
            if (problem === "args") setProblem(undefined);
          }}
        />
      </Field>
      {unpinned && (
        <p className="text-sm text-fg2">
          {t(
            "This command fetches the latest package version when it starts. Pin a version in Arguments to stop automatic updates.",
          )}
        </p>
      )}
      <Field
        label={t("Working folder")}
        optional
        error={problem === "cwd" ? problemMessage("cwd") : undefined}
      >
        <Input
          value={cwd}
          disabled={busy}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => {
            setCwd(e.target.value);
            if (problem === "cwd") setProblem(undefined);
          }}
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
      {failed && (
        <p role="alert">{t("Could not confirm the addition. Check Connections before trying again.")}</p>
      )}
    </div>
  );
}

function LocalFollowThrough({
  server,
  program,
  example,
  refresh,
  show,
}: {
  server: LocalAccount;
  program: LocalProgramPlan;
  example: string;
  refresh: () => void;
  show: (id: string) => void;
}) {
  const check = useAction("mcp.test", { quiet: true });
  const envKeys = new Set(Object.keys(server.transport.env ?? {}));
  const missingKey = program.fields.some((field) => !envKeys.has(field.env));
  const blocked = !server.enabled || !!server.asking || server.restricted;
  const ready = !blocked && !missingKey && !check.isPending && !check.error && server.state === "ready";
  const failure =
    canReviewStartup(server) && server.state === "failed"
      ? (startupRecovery(server.last_error) ?? previousStartupFailure)
      : undefined;
  return (
    <div className="space-y-3 border-t border-line pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="min-w-0 wrap-anywhere font-medium">
          <bdi>{cleanText(server.title)}</bdi> · {t("Local program")}
        </span>
        <Button size="sm" onClick={() => show(server.id)}>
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
            : server.asking
              ? t("The account changed. Review it in Connections.")
              : t("Switched off")}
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
              busy={check.isPending}
              onClick={() => check.mutate({ id: server.id }, { onSettled: refresh })}
            >
              {ready ? t("Check again") : t("Check tools")}
            </Button>
          </div>
          {check.error && !failure && (
            <p role="alert">{t("Could not check tools. Review the program settings before trying again.")}</p>
          )}
          {ready &&
            (server.tools.length ? (
              <AppChat server={server} example={example} />
            ) : (
              <p role="status">{t("No tools available for agents. Check the server to refresh its list.")}</p>
            ))}
        </>
      )}
    </div>
  );
}

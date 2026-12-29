import { TeamTools } from "./team-tools";
import { ImportPlugin } from "@/features/connections/import-plugin";
import { Plus, Trash2 } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { McpServer, McpServerState } from "@/contracts";
import { asError, useAction, useCall, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  Empty,
  ErrorNote,
  Field,
  Input,
  IconButton,
  List,
  Load,
  Row,
  Section,
  Select,
  type StateWords,
  StateLabel,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { Directory, ImportServers, type Destination } from "./directory";
import { useOwner } from "@/shell/role";
import { ManageOffers } from "./offer-management";
import { OfferedHere } from "./workspace-offers";
import { canReviewStartup, previousStartupFailure, startupRecovery } from "./startup-recovery";

/** What a server is doing, in the words the rest of Connections uses. */
export function serverState(
  s: Pick<McpServer, "enabled" | "state" | "offered"> & { restricted?: boolean },
): string {
  if (s.restricted) return "team_restricted";
  if (s.offered && !s.offered.assigned) return "offer_withdrawn";
  if (!s.enabled) return "switched_off";
  const m: Record<McpServerState, string> = {
    added: "not_tried",
    ready: "ready",
    failed: "failed",
    removed: "removed",
  };
  return m[s.state];
}
export const serverWords: StateWords = {
  team_restricted: ["needs", "Restricted by team"],
  switched_off: ["quiet", "Switched off"],
  offer_withdrawn: ["needs", "Offer withdrawn"],
  not_tried: ["quiet", "Not tried yet"],
};

/** Tool servers (MCP): programs and services that give agents more tools. */
export function Servers({ filter = "", expanded = false }: { filter?: string; expanded?: boolean }) {
  const has = useHas("mcp.list");
  const workspace = useWorkspace();
  const owner = useOwner();
  const [adding, setAdding] = useState<Destination | null>(null);
  const [browse, setBrowse] = useState(false);
  const [importing, setImporting] = useState(false);
  const canImport = useHas("mcp.import");
  const list = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const policy = useOp(
    "devices.team_integration_policy",
    {},
    { enabled: owner === true, topics: ["devices", "mcp_servers"] },
  );
  const restricted = policy.data?.allow_personal_integrations === false;
  if (!has) return null;
  const add = owner ? (
    <div className="flex flex-wrap gap-2">
      {!restricted && (
        <>
          <Button size="sm" onClick={() => setBrowse(true)}>
            {t("Browse MCP servers")}
          </Button>
          <ImportPlugin />
          {canImport && (
            <Button size="sm" onClick={() => setImporting(true)}>
              {t("Import MCP settings")}
            </Button>
          )}
          <Button size="sm" icon={Plus} onClick={() => setAdding({ name: "", url: "" })}>
            {t("Add a tool server")}
          </Button>
        </>
      )}
      <ManageOffers />
    </div>
  ) : undefined;
  const term = filter.toLowerCase();
  const match = (s: McpServer) =>
    [s.title, s.name, summary(s), ...s.tools.map((x) => x.tool)].some((value) =>
      value.toLowerCase().includes(term),
    );
  if (!expanded && filter && !list.data?.some(match) && !owner) return null;
  return (
    <Section title={t("Tool servers")}>
      <TeamTools />
      <p className="mb-2 max-w-prose text-fg2">
        {t("A tool server gives agents more tools, such as reading a calendar or searching a database.")}
      </p>
      <div className="mb-3">{add}</div>
      {restricted && (
        <p className="mb-3 text-fg2">{t("Personal integrations are switched off for this team.")}</p>
      )}
      <Load
        isEmpty={(v) => !v.some(match)}
        query={list}
        empty={
          <Empty title={filter ? t("No matching tool servers") : t("No tool servers yet")}>
            {t("Add one when an agent needs a tool Chausar does not have.")}
          </Empty>
        }
      >
        {(v) => (
          <List>
            {v.filter(match).map((s) => (
              <Row
                key={s.id}
                title={s.title}
                stack
                sub={
                  (s.transport.kind === "http"
                    ? s.last_error?.split("\n")[0]
                    : owner && canReviewStartup(s) && s.state === "failed"
                      ? said((startupRecovery(s.last_error) ?? previousStartupFailure).message)
                      : undefined) ??
                  (s.enabled && s.state === "ready"
                    ? t("{n} tools · {where}", { n: s.tools.length, where: summary(s) })
                    : summary(s))
                }
                meta={<StateLabel state={serverState(s)} words={serverWords} />}
                onOpen={() => openPanel("mcp", s.id)}
              />
            ))}
          </List>
        )}
      </Load>
      {owner && <OfferedHere key={workspace.id} filter={filter} />}
      {owner && !restricted && browse && (
        <Directory
          servers={list.data ?? []}
          initial={filter}
          onClose={() => setBrowse(false)}
          onChoose={(dest) => {
            setBrowse(false);
            setAdding(dest);
          }}
        />
      )}
      {owner && !restricted && importing && (
        <ImportServers
          onClose={() => {
            setImporting(false);
            void list.refetch();
          }}
        />
      )}
      {owner && !restricted && adding && (
        <Add key={`add:${workspace.id}`} initial={adding} onClose={() => setAdding(null)} />
      )}
    </Section>
  );
}

function summary(s: McpServer): string {
  return s.transport.kind === "http" ? s.transport.url : s.transport.command;
}

/** Add by address or as a program on this computer, saying plainly what a program can do. */
export function Add({
  initial,
  onClose,
  onAdded,
  checkOnAdd = true,
}: {
  checkOnAdd?: boolean;
  initial: Destination;
  onClose: () => void;
  onAdded?: (server: McpServer) => void;
}) {
  const [kind, setKind] = useState<"http" | "stdio">("http");
  const [httpMode, setHttpMode] = useState<"streamable" | "legacy">("streamable");
  const [name, setName] = useState(initial.name);
  const [url, setUrl] = useState(initial.url);
  const [cwd, setCwd] = useState("");
  const [token, setToken] = useState("");
  const [pairs, setPairs] = useState<{ key: string; value: string }[]>([]);
  const workspace = useWorkspace();
  const check = useAction("mcp.test");
  const [command, setCommand] = useState("");
  const [args, setArgs] = useState("");
  const call = useCall();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const lock = useRef(false);
  const live = useRef<symbol | undefined>(undefined);
  useLayoutEffect(() => {
    live.current = Symbol();
    return () => {
      live.current = undefined;
    };
  }, [call]);
  const forgetValues = () => {
    setToken("");
    setPairs((p) => p.map((v) => ({ ...v, value: "" })));
  };
  const added = (s: McpServer) => {
    if (checkOnAdd && s.enabled && s.transport.kind === "http" && !s.asking) check.mutate({ id: s.id });
    if (onAdded) onAdded(s);
    else {
      onClose();
      openPanel("mcp", s.id);
    }
  };
  const argv = argumentsForProgram(args);
  const names = pairs.map((p) => (kind === "http" ? p.key.trim().toLowerCase() : p.key.trim()));
  const valid = pairs.every(
    (p) =>
      p.key.trim() &&
      p.value &&
      !/[\r\n]/.test(p.value) &&
      (kind === "http" ? /^[a-zA-Z0-9_-]+$/ : /^[a-zA-Z_][a-zA-Z0-9_]*$/).test(p.key.trim()),
  );
  const bearer = token.trim().replace(/^Bearer(?: +|$)/i, "");
  const ready =
    valid &&
    new Set(names).size === pairs.length &&
    (!token ||
      (!names.includes("authorization") && !!bearer && !/\s/.test(bearer) && !/[\r\n]/.test(token))) &&
    name.trim() &&
    (kind === "http" ? url.trim() : command.trim() && argv);
  const fields = Object.fromEntries(pairs.map((p) => [p.key.trim(), p.value]));
  const switchKind = (to: "http" | "stdio") => {
    if (to !== kind) {
      setToken("");
      setPairs([]);
      setHttpMode("streamable");
      setKind(to);
    }
  };
  return (
    <Dialog open onOpenChange={(o) => !o && !lock.current && onClose()} title={t("Add a tool server")}>
      <form
        className="flex flex-col gap-4"
        onSubmit={async (e) => {
          e.preventDefault();
          const ticket = live.current;
          if (!ticket || !ready || lock.current) return;
          lock.current = true;
          setPending(true);
          setError(undefined);
          forgetValues();
          try {
            const saved = await call("mcp.add", {
              name: name.trim(),
              transport:
                kind === "http"
                  ? {
                      kind: "http",
                      url: url.trim(),
                      ...(httpMode === "legacy" ? { legacy_sse: true } : {}),
                      headers: token ? { ...fields, Authorization: "Bearer " + bearer } : fields,
                    }
                  : {
                      kind: "stdio",
                      command: command.trim(),
                      args: argv ?? [],
                      cwd: cwd.trim() || null,
                      env: fields,
                    },
            });
            if (ticket === live.current) added(saved);
          } catch (e) {
            if (ticket === live.current) setError(asError(e));
          } finally {
            lock.current = false;
            if (ticket === live.current) setPending(false);
          }
        }}
      >
        <fieldset disabled={pending} className="flex min-w-0 flex-col gap-4">
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("Workspace · {name}", { name: workspace.name })}
          </p>
          <div className="flex gap-2" role="group" aria-label={t("Where it runs")}>
            <Button kind={kind === "http" ? "primary" : "plain"} onClick={() => switchKind("http")}>
              {t("A web address")}
            </Button>
            <Button kind={kind === "stdio" ? "primary" : "plain"} onClick={() => switchKind("stdio")}>
              {t("A program on this computer")}
            </Button>
          </div>
          <Field label={t("Name")} hint={t("Letters and digits. Agents see its tools under this name.")}>
            <Input value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
          </Field>
          {kind === "http" ? (
            <>
              {initial.name === "T3 Code" && (
                <p className="text-sm">
                  {t(
                    "Paste the MCP address from T3 Code on this computer. Put its access token in the private field.",
                  )}
                </p>
              )}
              <Field label={t("Address")}>
                <Input
                  value={url}
                  onChange={(e) => {
                    setUrl(e.target.value);
                    forgetValues();
                  }}
                  inputMode="url"
                  autoComplete="off"
                  placeholder="https://"
                />
              </Field>
              <Field label={t("Connection type")}>
                <Select
                  value={httpMode}
                  options={[
                    { value: "streamable", label: t("Streamable HTTP") },
                    { value: "legacy", label: t("Legacy HTTP + SSE") },
                  ]}
                  onChange={(mode) => {
                    setHttpMode(mode);
                    forgetValues();
                  }}
                />
              </Field>
              <Field
                label={t("Private access token")}
                error={
                  token && (!bearer || /\s/.test(bearer) || /[\r\n]/.test(token))
                    ? t("Enter the token without spaces or line breaks.")
                    : undefined
                }
                optional
                hint={t(
                  "Leave blank to sign in through your browser. A token is sent only to this address as a bearer token.",
                )}
              >
                <Input
                  type="password"
                  autoComplete="off"
                  value={token}
                  onChange={(e) => setToken(e.target.value)}
                />
              </Field>
              {token && names.includes("authorization") && (
                <p role="alert">{t("Use either the token or the Authorization header.")}</p>
              )}
            </>
          ) : (
            <>
              <p className="text-fg2">
                {t(
                  "A program runs on this computer with your own access. It can read your files and use anything you are signed in to. Add only a program you trust.",
                )}
              </p>
              <Field label={t("Program")}>
                <Input
                  value={command}
                  onChange={(e) => {
                    setCommand(e.target.value);
                    forgetValues();
                  }}
                  autoComplete="off"
                />
              </Field>
              <Field label={t("Working folder")} optional>
                <Input
                  value={cwd}
                  onChange={(e) => {
                    setCwd(e.target.value);
                    forgetValues();
                  }}
                  autoComplete="off"
                />
              </Field>
              <Field
                label={t("Arguments")}
                optional
                hint={t("Separate with spaces or use a JSON list for arguments with spaces.")}
                error={!argv ? t("Enter a list of text values.") : undefined}
              >
                <Input
                  value={args}
                  onChange={(e) => {
                    setArgs(e.target.value);
                    forgetValues();
                  }}
                  autoComplete="off"
                />
              </Field>
            </>
          )}
          <p className="text-sm text-mute">
            {kind === "http"
              ? !checkOnAdd
                ? t("Adding only saves the address. Check the tools next to see what is available.")
                : t(
                    "Adding checks this address. Sign in on the next screen if needed. Put keys in headers, never in the address.",
                  )
              : t("Keep keys in environment variables, never in arguments.")}
          </p>
          {pairs.map((p, index) => (
            <div key={index} className="flex items-end gap-2">
              <Field label={kind === "http" ? t("Header name") : t("Variable name")}>
                <Input
                  autoComplete="off"
                  value={p.key}
                  onChange={(e) =>
                    setPairs(
                      pairs.map((v, i) => (index === i ? { ...v, key: e.target.value, value: "" } : v)),
                    )
                  }
                />
              </Field>
              <Field label={t("Private value")}>
                <Input
                  autoComplete="new-password"
                  type="password"
                  value={p.value}
                  onChange={(e) =>
                    setPairs(pairs.map((v, i) => (index === i ? { ...v, value: e.target.value } : v)))
                  }
                />
              </Field>
              <IconButton
                label={t("Remove value")}
                icon={Trash2}
                onClick={() => setPairs(pairs.filter((_, i) => i !== index))}
              />
            </div>
          ))}
          {(!valid || new Set(names).size !== pairs.length) && (
            <p className="text-sm text-fail">
              {t("Use a different name for each value and fill in both fields.")}
            </p>
          )}
          <Button kind="plain" size="sm" onClick={() => setPairs([...pairs, { key: "", value: "" }])}>
            {kind === "http" ? t("Add a private header") : t("Add an environment variable")}
          </Button>
          {error && <ErrorNote error={error} />}
          <div className="flex gap-2">
            <Button kind="primary" type="submit" busy={pending} disabled={!ready}>
              {kind === "stdio" ? t("Add program") : t("Add")}
            </Button>
            <Button kind="ghost" onClick={onClose}>
              {t("Not now")}
            </Button>
          </div>
        </fieldset>
      </form>
    </Dialog>
  );
}

function argumentsForProgram(raw: string): string[] | null {
  if (!raw.trimStart().startsWith("[")) return raw.split(/\s+/).filter(Boolean);
  try {
    const values: unknown = JSON.parse(raw);
    return Array.isArray(values) && values.every((v) => typeof v === "string") ? values : null;
  } catch {
    return null;
  }
}

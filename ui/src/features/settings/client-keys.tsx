import { Plus } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { Agent } from "@/contracts";
import { asError, type EngineError, useAction, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  CopyButton,
  Dialog,
  ErrorNote,
  Field,
  Input,
  List,
  Load,
  Section,
  Select,
  Time,
  toast,
} from "@/kit";
import {
  type ClientKeyCapacity,
  type ClientKeyLimits,
  type ClientKeySettingsOutput,
  ClientKeyLimitsSummary,
  clientKeyLimitReached,
  clientKeyLimits,
} from "./client-keys-limits";
import { McpTaskCallbacks, useMcpCallbackAccess } from "./mcp-task-callbacks";
import { SettingTarget } from "./target";

const client = {
  mcp: {
    title: "MCP client keys",
    use: "MCP clients can start and follow text tasks with the selected agents.",
    address: "MCP endpoint",
    env: "CHAUSAR_MCP_CLIENT=true",
    create: "Create MCP key",
    created: "MCP client key created",
    copyTo: "Copy the key to the MCP client’s bearer token field. This is the only time it is shown.",
    issue: "devices.mcp_key_issue",
    revoke: "devices.mcp_key_revoke",
  },
  model: {
    title: "Model API keys",
    use: "OpenAI-compatible clients can chat with the selected agents as models.",
    address: "Model API base URL",
    env: "CHAUSAR_OPENAI_COMPAT=true",
    create: "Create model API key",
    created: "Model API key created",
    copyTo: "Copy the key to the model client’s API key field. This is the only time it is shown.",
    issue: "devices.model_key_issue",
    revoke: "devices.model_key_revoke",
  },
} as const;

type Audience = keyof typeof client;
type Settings = ClientKeySettingsOutput;
type Key = Settings[Audience]["keys"][number];
type Reader = Settings["readers"][number];

export function ClientKeys() {
  const workspace = useWorkspace();
  const canLimit = useHasAll(["devices.set_client_request_limit"]);
  const canManageCallbacks = useMcpCallbackAccess();
  const spaces = useOp("workspaces.list", {});
  const agents = useOp("agents.list", { include_archived: true });
  const settings = useOp(
    "devices.client_key_settings",
    {},
    {
      topics: ["settings", "model_client_keys", "workspaces", "devices", "holds"],
    },
  );
  const name = workspaceName(workspace, spaces.data);
  const refresh = () => void settings.refetch();
  const ready = !settings.isFetching && !settings.error;

  return (
    <>
      <p className="mb-4 text-sm text-fg2">{t("Client keys for {workspace}", { workspace: name })}</p>
      {agents.error && <ErrorNote error={agents.error} onRetry={() => void agents.refetch()} />}
      {settings.error && settings.data && (
        <ErrorNote className="mb-4" error={settings.error} onRetry={refresh} />
      )}
      <Load query={settings}>
        {(data) => {
          const limits = clientKeyLimits(data as Settings);
          return (
            <>
              <ClientKeyLimitsSummary limits={limits} className="mb-8" />
              {canLimit && data.requests_per_hour != null && (
                <SettingTarget name="client-request-limit" className="mb-10 last:mb-0">
                  <RequestLimit
                    key={data.requests_per_hour}
                    saved={data.requests_per_hour}
                    refresh={refresh}
                  />
                </SettingTarget>
              )}
              {(["mcp", "model"] as const).map((audience) => (
                <SettingTarget
                  key={`${workspace.id}/${audience}`}
                  name={audience === "mcp" ? "mcp-client-keys" : "model-api-keys"}
                  className="mb-10 last:mb-0"
                >
                  <KeyGroup
                    audience={audience}
                    group={data[audience]}
                    scriptsOff={(data as Settings).scripts_off}
                    readers={data.readers}
                    agents={agents.data}
                    workspace={name}
                    enabled={ready}
                    limits={limits}
                    refresh={refresh}
                    callbacks={
                      audience === "mcp" && canManageCallbacks
                        ? {
                            workspaceId: workspace.id,
                            enabled: ready,
                            refresh,
                          }
                        : undefined
                    }
                  />
                </SettingTarget>
              ))}
            </>
          );
        }}
      </Load>
    </>
  );
}

function RequestLimit({ saved, refresh }: { saved: number; refresh: () => void }) {
  const [value, choose] = useState(String(saved));
  const save = useAction("devices.set_client_request_limit", {
    quiet: true,
    onSuccess: () => {
      refresh();
      toast(t("Saved"));
    },
  });
  return (
    <Section title={t("Local scripts")}>
      <Field
        label={t("Requests an hour per agent")}
        hint={t(
          "Each agent has its own limit on this computer. MCP tasks and model API messages count together. Reading results and chatting here do not count.",
        )}
      >
        <Select
          value={value}
          onChange={choose}
          disabled={save.isPending}
          options={["30", "60", "120", "300", "1000"].map((n) => ({ value: n, label: n }))}
        />
      </Field>
      <Button
        busy={save.isPending}
        disabled={Number(value) === saved || save.error?.code === "conflict"}
        onClick={() => save.mutate({ per_hour: Number(value), expected_per_hour: saved })}
      >
        {t("Save hourly limit")}
      </Button>
      {save.error && (
        <ErrorNote
          error={save.error}
          onRetry={() => {
            save.reset();
            refresh();
          }}
        />
      )}
    </Section>
  );
}

export function KeyGroup({
  audience,
  group,
  readers,
  agents,
  workspace,
  agent,
  scriptsOff = [],
  enabled = true,
  limits,
  refresh,
  callbacks,
}: {
  audience: Audience;
  group: Settings[Audience];
  readers: Reader[];
  agents: Agent[] | undefined;
  workspace: string;
  agent?: Agent;
  scriptsOff?: string[];
  enabled?: boolean;
  limits?: ClientKeyLimits;
  refresh?: () => void;
  callbacks?: { workspaceId: string; enabled: boolean; refresh: () => void };
}) {
  const spec = client[audience];
  const [creating, setCreating] = useState(false);
  const [revoking, setRevoking] = useState<Key>();
  const active = (agent ? [agent] : agents)?.filter((a) => a.state === "active" && !a.hidden) ?? [];
  const eligible = active.filter((a) => !scriptsOff.includes(a.id));
  const options = readers
    .map((reader) => ({
      ...reader,
      agents: eligible.filter((agent) => reader.chat_agents?.includes(agent.id) ?? true),
    }))
    .filter((reader) => reader.agents.length > 0);
  const names = new Map(agents?.map(({ id, name }) => [id, name]));
  const keys = agent ? group.keys.filter((key) => key.bot_ids.includes(agent.id)) : group.keys;
  const revocable = (key: Key) => key.revoked_at == null && (!agent || key.bot_ids.length === 1);
  const toRevoke = revoking && keys.find((key) => key.id === revoking.id && revocable(key));
  const capacity = limits?.capacity;
  const atLimit = capacity?.atLimit ?? false;

  return (
    <Section title={t(spec.title)}>
      <div className="space-y-3">
        <p className="text-sm text-fg2">{t(spec.use)}</p>
        <div className="rounded-md border border-line px-3 py-2 text-sm">
          <p className="font-medium">
            {group.endpoint ? t("Endpoint on for this computer") : t("Endpoint off")}
          </p>
          {group.endpoint ? (
            <div className="mt-1 flex flex-wrap items-center gap-x-2 text-fg2">
              <span>{t(spec.address)}</span>
              <code className="break-all" dir="ltr">
                {group.endpoint}
              </code>
              <CopyButton text={group.endpoint} label={t("Copy endpoint address")} />
            </div>
          ) : (
            <p className="mt-1 text-fg2">
              {t("To use a key, start Chausar on this computer with {setting}.", { setting: spec.env })}
            </p>
          )}
        </div>
        <div>
          <Button
            icon={Plus}
            disabled={!enabled || options.length === 0 || atLimit}
            onClick={() => setCreating(true)}
          >
            {t(spec.create)}
          </Button>
          {active.length > eligible.length && (
            <p className="mt-2 text-sm text-fg2">{t("Only agents with local scripts on can get a key.")}</p>
          )}
          {atLimit && capacity && (!agent || active.length > 0) ? (
            <p className="mt-2 text-sm text-fg2" role="status">
              {clientKeyLimitReached(capacity)}
            </p>
          ) : (
            agents &&
            options.length === 0 &&
            (eligible.length > 0 || (!agent && active.length === 0)) && (
              <p className="mt-2 text-sm text-fg2">
                {t(
                  agent
                    ? "To create a key, pair a member device with chat access to this agent."
                    : "To create a key, pair a member device with chat access to an active agent in this workspace.",
                )}
              </p>
            )
          )}
        </div>
        {keys.length ? (
          <List>
            {keys.map((key) => (
              <li key={key.id} className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2 py-3">
                <div className="min-w-0 flex-1 wrap-anywhere">
                  <p className="font-medium">{key.name}</p>
                  <dl className="text-sm text-fg2">
                    <div className="flex flex-wrap gap-x-2">
                      <dt className="font-medium">{t("Member device")}</dt>
                      <dd>{key.device_name}</dd>
                    </div>
                    <div className="flex flex-wrap gap-x-2">
                      <dt className="font-medium">{t("Agents")}</dt>
                      <dd>
                        {key.bot_ids
                          .map((id) =>
                            scriptsOff.includes(id)
                              ? t("{agent} (scripts off)", { agent: names.get(id) ?? id })
                              : (names.get(id) ?? id),
                          )
                          .join(", ")}
                      </dd>
                    </div>
                  </dl>
                  <p className="text-sm text-fg2">
                    {key.revoked_at != null
                      ? t("Key revoked")
                      : key.reader_grant_active
                        ? t("Key issued")
                        : t("Member access ended")}
                    {" · "}
                    <Time at={key.revoked_at ?? key.created_at} />
                  </p>
                  {key.revoked_at == null && !key.reader_grant_active && capacity && (
                    <p className="text-sm text-fg2">
                      {t("Still counts toward the client key limit until revoked.")}
                    </p>
                  )}
                  {callbacks?.workspaceId === key.workspace_id &&
                    key.revoked_at == null &&
                    key.reader_grant_active &&
                    typeof key.callback_enabled === "boolean" && (
                      <McpTaskCallbacks
                        keyId={key.id}
                        name={key.name}
                        active={key.callback_enabled}
                        enabled={callbacks.enabled}
                        refresh={callbacks.refresh}
                      />
                    )}
                </div>
                {revocable(key) && (
                  <Button size="sm" disabled={!enabled} onClick={() => setRevoking(key)}>
                    {t("Revoke key")}
                  </Button>
                )}
                {agent && key.bot_ids.length > 1 && key.revoked_at == null && (
                  <p className="text-sm text-fg2">{t("Manage this shared key in workspace settings.")}</p>
                )}
              </li>
            ))}
          </List>
        ) : (
          <p className="text-sm text-fg2">
            {t(agent ? "No keys for this agent." : "No keys in this workspace.")}
          </p>
        )}
      </div>
      {creating && (
        <CreateKey
          audience={audience}
          workspace={workspace}
          readers={options}
          agent={agent}
          enabled={enabled}
          capacity={capacity}
          refresh={refresh}
          close={() => setCreating(false)}
        />
      )}
      {toRevoke && (
        <RevokeKey
          audience={audience}
          entry={toRevoke}
          enabled={enabled}
          hasCapacity={capacity !== undefined}
          refresh={refresh}
          close={() => setRevoking(undefined)}
        />
      )}
    </Section>
  );
}

function CreateKey({
  audience,
  workspace,
  readers,
  agent,
  enabled,
  capacity,
  refresh,
  close,
}: {
  audience: Audience;
  workspace: string;
  readers: (Reader & { agents: Agent[] })[];
  agent?: Agent;
  enabled: boolean;
  capacity?: ClientKeyCapacity;
  refresh?: () => void;
  close: () => void;
}) {
  const spec = client[audience];
  const workspaceId = useWorkspace().id;
  const call = useCall();
  const [name, setName] = useState("");
  const [device, setDevice] = useState("");
  const [selected, setSelected] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  // Keep the secret in this dialog only, outside the query and mutation caches.
  const [secret, setSecret] = useState<string>();
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);
  useEffect(() => {
    if (!secret) return;
    const hide = () => flushSync(close);
    window.addEventListener("pagehide", hide);
    return () => window.removeEventListener("pagehide", hide);
  }, [close, secret]);

  const reader = readers.find((item) => item.id === device);
  const choices = reader?.agents ?? [];
  const botIds = choices
    .filter(({ id }) => (agent ? id === agent.id : selected.includes(id)))
    .map(({ id }) => id);
  const trimmed = name.trim();
  const nameTooLong = Array.from(trimmed).length > 80;
  const atLimit = capacity?.atLimit ?? false;
  const selectionCurrent = agent ? botIds.length === 1 : botIds.length === selected.length;
  const ready =
    enabled &&
    !atLimit &&
    !!reader &&
    selectionCurrent &&
    botIds.length > 0 &&
    trimmed.length > 0 &&
    !nameTooLong;
  async function create() {
    if (pending.current || !ready) return;
    const request = new AbortController();
    pending.current = request;
    setBusy(true);
    setError(undefined);
    try {
      const result = await call(
        spec.issue,
        { name: trimmed, device_id: device, workspace_id: workspaceId, bot_ids: botIds },
        request.signal,
      );
      if (!request.signal.aborted) {
        setSecret(result.key);
        refresh?.();
      }
    } catch (cause) {
      if (!request.signal.aborted) {
        const next = asError(cause);
        setError(next);
        if (next.code === "conflict") refresh?.();
      }
    } finally {
      if (!request.signal.aborted) {
        pending.current = null;
        setBusy(false);
      }
    }
  }

  if (secret !== undefined) {
    return (
      <Dialog
        open
        onOpenChange={(open) => !open && close()}
        title={t(spec.created)}
        about={t(spec.copyTo)}
        actions={
          <Button kind="primary" onClick={close}>
            {t("Done")}
          </Button>
        }
      >
        <Field label={t("Client key")}>
          <div className="flex items-center gap-2">
            <Input
              value={secret}
              readOnly
              autoComplete="off"
              spellCheck={false}
              dir="ltr"
              className="font-mono"
            />
            <CopyButton text={secret} label={t("Copy client key")} />
          </div>
        </Field>
      </Dialog>
    );
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && close()}
      title={t(spec.create)}
      about={
        agent
          ? t("This key uses the member device’s chat access to {agent} in {workspace}.", {
              agent: agent.name,
              workspace,
            })
          : t("This key uses the member device’s chat access to the chosen agents in {workspace}.", {
              workspace,
            })
      }
      actions={
        <Button kind="primary" busy={busy} disabled={!ready} onClick={() => void create()}>
          {t("Create key")}
        </Button>
      }
    >
      <div className="space-y-4">
        {error && <ErrorNote error={error} />}
        {device && (!reader || !selectionCurrent) && (
          <p role="alert" className="text-sm text-fg2">
            {t("Agent access changed. Close this window and choose again.")}
          </p>
        )}
        {!error && atLimit && capacity && (
          <p role="status" className="text-sm text-fg2">
            {clientKeyLimitReached(capacity)}
          </p>
        )}
        <Field
          label={t("Key name")}
          hint={t("Use a name that identifies the client.")}
          error={nameTooLong ? t("Use 80 characters or fewer.") : undefined}
        >
          <Input value={name} onChange={(e) => setName(e.target.value)} disabled={busy} />
        </Field>
        <Field label={t("Member device")}>
          <Select
            value={reader?.id}
            onChange={(id) => {
              setDevice(id);
              setSelected([]);
            }}
            disabled={busy}
            options={readers.map((item) => ({
              value: item.id,
              label: readers.some((other) => other.id !== item.id && other.name === item.name)
                ? `${item.name} · ${item.id.slice(-6)}`
                : item.name,
            }))}
          />
        </Field>
        {!agent && choices.length > 0 && (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-2 font-medium">{t("Agents this key can use")}</legend>
            {choices.map(({ id, name }) => (
              <Checkbox
                key={id}
                label={name}
                checked={botIds.includes(id)}
                disabled={busy}
                onChange={(checked) =>
                  setSelected((before) => (checked ? [...before, id] : before.filter((item) => item !== id)))
                }
              />
            ))}
          </fieldset>
        )}
      </div>
    </Dialog>
  );
}

function RevokeKey({
  audience,
  entry,
  enabled,
  hasCapacity,
  refresh,
  close,
}: {
  audience: Audience;
  entry: Key;
  enabled: boolean;
  hasCapacity: boolean;
  refresh?: () => void;
  close: () => void;
}) {
  const workspace = useWorkspace().id;
  const revoke = useAction(client[audience].revoke, {
    quiet: true,
    onSuccess: () => {
      refresh?.();
      close();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !revoke.isPending && close()}
      title={t("Revoke {name}?", { name: entry.name })}
      about={
        !entry.reader_grant_active && hasCapacity
          ? t("Member access already ended. Revoking this key frees a place in your client key limit.")
          : t("Revoking this key ends the client’s access.")
      }
      actions={
        <Button
          kind="danger"
          busy={revoke.isPending}
          disabled={!enabled}
          onClick={() => revoke.mutate({ id: entry.id, workspace_id: workspace })}
        >
          {t("Revoke key")}
        </Button>
      }
    >
      {revoke.error && (
        <ErrorNote
          error={revoke.error}
          onRetry={
            refresh
              ? () => {
                  revoke.reset();
                  refresh();
                }
              : undefined
          }
        />
      )}
    </Dialog>
  );
}

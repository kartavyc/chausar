import { type Agent, type Output, useCurrentServer, useHas, useOp, useStatus } from "@/engine";
import { t, tn } from "@/i18n";
import { ErrorNote, Facts, Load, Section } from "@/kit";
import { Link } from "@/shell/router";

export function ScriptAccess({ agent }: { agent: Agent }) {
  const server = useCurrentServer();
  const host = window.__CHAUSAR__;
  const supported = useHas("devices.client_key_settings");
  const online = useStatus().state === "online";
  const here = host?.url === server.url && host.token === server.token;
  const me = useOp(
    "people.me",
    {},
    { enabled: supported && here && online, topics: ["devices", "workspaces"] },
  );
  const canManage = supported && here && online && !me.error && me.data?.host_owner === true;
  const settings = useOp(
    "devices.client_key_settings",
    {},
    {
      enabled: canManage && online,
      topics: ["model_client_keys", "workspaces", "devices", "holds"],
    },
  );
  return (
    <Section title={t("Local scripts")}>
      <div className="space-y-2 text-sm">
        <p className="text-fg2">
          {t(
            "Scripts can start text tasks through client keys. Each key uses a paired member’s chat access to the selected agents.",
          )}
        </p>
        {canManage ? (
          <>
            {agent.hidden || agent.state !== "active" ? (
              <p className="text-fg2">{t("Client keys can start tasks only with active, visible agents.")}</p>
            ) : settings.error ? (
              <ErrorNote error={settings.error} onRetry={() => void settings.refetch()} />
            ) : (
              <Load query={settings}>
                {(data) => (
                  <Facts
                    rows={[
                      [t("MCP client keys"), keyStatus(data, "mcp", agent.id)],
                      [t("Model API keys"), keyStatus(data, "model", agent.id)],
                    ]}
                  />
                )}
              </Load>
            )}
            <Link to="/settings/client-keys" className="underline underline-offset-2">
              {t("Manage client keys for this workspace")}
            </Link>
          </>
        ) : (
          <p className="text-fg2">
            {supported
              ? t("Manage client keys in Settings on the computer hosting this workspace.")
              : t("Client key settings are unavailable on this engine.")}
          </p>
        )}
      </div>
    </Section>
  );
}

function keyStatus(data: Output<"devices.client_key_settings">, audience: "mcp" | "model", agent: string) {
  const group = data[audience];
  if (!group.endpoint) return t("Endpoint off");
  const count = group.keys.filter(
    (key) =>
      key.revoked_at == null &&
      key.reader_grant_active &&
      key.bot_ids.includes(agent) &&
      data.readers.some(
        (reader) => reader.id === key.device_id && (reader.chat_agents?.includes(agent) ?? true),
      ),
  ).length;
  return count
    ? tn(count, "1 key has access to this agent.", "{n} keys have access to this agent.", { n: count })
    : t("No keys have access to this agent.");
}

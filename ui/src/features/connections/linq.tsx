import { useState } from "react";
import type { Connection, ConnectStep } from "@/contracts";
import { useCurrentServer, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Field, Input, Select } from "@/kit";

export function LinqCallback({ id }: { id: string }) {
  const server = useCurrentServer();
  const path = `/hooks/connect/linq/${encodeURIComponent(id)}`;
  const origin = URL.canParse(server.url) ? new URL(server.url) : undefined;
  const https = origin?.protocol === "https:" ? origin.origin + path : undefined;
  return (
    <Field
      label={t("Linq webhook")}
      hint={
        <>
          {https
            ? t("Use this public HTTPS address in Linq.")
            : t("Add this path to your public HTTPS relay address. Linq needs to reach this computer.")}{" "}
          {t("Subscribe to these Linq V3 events.")}{" "}
          <code className="wrap-anywhere">
            message.received, message.sent, message.delivered, message.read, message.failed
          </code>
        </>
      }
    >
      <Input readOnly value={https ?? path} onFocus={(e) => e.currentTarget.select()} />
    </Field>
  );
}

export function LinqFields({ form, busy }: { form: Extract<ConnectStep, { step: "form" }>; busy: boolean }) {
  const ws = useWorkspace();
  const { team, query } = useAgents();
  const fixed = form.fields.find((f) => f.name === "agent_id")?.default;
  const [agent, choose] = useState(fixed ?? "");
  const choices = team.filter((a) => a.workspace_id === ws.id && a.state === "active" && !a.hidden);
  const picked = !query.error && choices.find((a) => a.id === agent);
  return (
    <>
      <LinqCallback id={form.connection_id} />
      <Field
        label={t("Agent for this line")}
        hint={t("This agent can help draft replies. Only you can send them.")}
      >
        <Select
          value={picked ? agent : ""}
          options={choices.map((a) => ({ value: a.id, label: agentName(a) }))}
          disabled={busy || !!fixed || !!query.error}
          onChange={choose}
        />
        <input type="hidden" name="agent_id" value={picked ? agent : ""} />
      </Field>
      {!query.isLoading && (!choices.length || query.error || (fixed && !picked)) && (
        <p role="status">
          {t(
            "Check that your agent is active in this workspace. To switch agents, disconnect this line first.",
          )}
        </p>
      )}
      {form.fields
        .filter((f) => f.name !== "agent_id")
        .map((f) => (
          <Field key={f.name} label={t(f.label)} hint={f.help && t(f.help)}>
            <Input
              name={f.name}
              type={f.secret ? "password" : f.name === "line" ? "tel" : "url"}
              autoComplete="off"
              defaultValue={f.secret ? undefined : (f.default ?? undefined)}
              readOnly={!f.secret && !!f.default}
              required
              disabled={busy}
            />
          </Field>
        ))}
      <p className="text-sm text-fg2">
        {t(
          "Setup checks the fields locally. Each reply checks the chat and both numbers with Linq before sending.",
        )}
      </p>
      <Button kind="primary" type="submit" busy={busy} disabled={!picked}>
        {t("Save Linq line")}
      </Button>
    </>
  );
}

export function LinqLine({ connection }: { connection: Connection }) {
  const { byId } = useAgents();
  const config = connection.config;
  const id = config && typeof config === "object" && "agent_id" in config ? config.agent_id : undefined;
  const agent = typeof id === "string" ? byId.get(id) : undefined;
  return (
    <>
      <p className="text-sm" role="status">
        {agent && agent.workspace_id === connection.workspace_id && agent.state === "active" && !agent.hidden
          ? t("Linq texts go to {name} for draft help on request.", { name: agentName(agent) })
          : t(
              "Check that your agent is active in this workspace. To switch agents, disconnect this line first.",
            )}
      </p>
      <LinqCallback id={connection.id} />
      <p className="text-sm text-fg2">
        {t(
          "Send a direct text to your line and look for it in Inbox. Disconnecting here removes the saved keys. Remove the webhook in Linq too.",
        )}
      </p>
    </>
  );
}

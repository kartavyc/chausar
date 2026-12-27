import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { McpEventWatch as Watch, RoutineCheck } from "@/contracts";
import { asError, useEngine, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Select, Textarea } from "@/kit";

export const eventWatch = (check?: RoutineCheck | null) => check?.mcp_event;

function eventFields(schema: unknown) {
  const fields = schema && typeof schema === "object" ? schema : {};
  const required =
    "required" in fields && Array.isArray(fields.required)
      ? fields.required.filter((name): name is string => typeof name === "string")
      : [];
  const props = "properties" in fields && fields.properties;
  return { required, fields: props && typeof props === "object" ? Object.keys(props) : [] };
}

export function emptyWatch(server_id = ""): Watch {
  return { server_id, name: "", connection: "", definition: "", arguments: {} };
}

export function useEventDiscovery() {
  return useHas("mcp.event_servers");
}

// Event discovery can contact the chosen server. Only a click may start or retry it.
function useEvents(id: string) {
  const engine = useEngine();
  const { id: workspace } = useWorkspace();
  return useQuery({
    queryKey: ["mcp.event_types", workspace, { id }],
    queryFn: ({ signal }) =>
      engine.call("mcp.event_types", { id }, { workspace, signal }).catch((error) => {
        throw asError(error);
      }),
    enabled: false,
    retry: false,
    meta: { topics: ["mcp_servers"] },
  });
}

export function McpEventPicker({ watch, change }: { watch: Watch; change: (watch: Watch) => void }) {
  const servers = useOp("mcp.event_servers", {}, { topics: ["mcp_servers"] });
  const events = useEvents(watch.server_id);
  const [choice, setChoice] = useState(watch);
  const [draft, setDraft] = useState(JSON.stringify(watch.arguments, null, 2));
  const [invalid, setInvalid] = useState(false);
  const selected = events.data?.find((type) => type.name === choice.name);
  const { required, fields } = eventFields(selected?.input_schema);
  function update(next: Watch, text: string, keys: string[]) {
    setChoice(next);
    setDraft(text);
    let arguments_: Record<string, unknown> | undefined;
    try {
      const parsed: unknown = JSON.parse(text);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        arguments_ = parsed as Record<string, unknown>;
      }
    } catch {
      // Keep the owner's text in the editor until it is a complete object.
    }
    const ready = !!arguments_ && keys.every((key) => Object.hasOwn(arguments_!, key));
    setInvalid(!ready);
    change(ready && arguments_ ? { ...next, arguments: arguments_ } : emptyWatch(next.server_id));
  }
  return (
    <div className="space-y-3">
      <Field label={t("MCP connection")}>
        <Select
          value={watch.server_id}
          placeholder={t("Choose a connection")}
          onChange={(server_id) => update(emptyWatch(server_id), "{}", [])}
          options={(servers.data ?? []).map((server) => ({
            value: server.id,
            label: `${server.title} · ${server.address}`,
          }))}
        />
      </Field>
      {servers.data?.length === 0 && (
        <p className="text-sm text-fg2">
          {t("Add a Streamable HTTP server in Connections to look for events.")}
        </p>
      )}
      {servers.error && <ErrorNote error={servers.error} />}
      {watch.server_id && (
        <Button busy={events.isFetching} onClick={() => void events.refetch()}>
          {t("Find events")}
        </Button>
      )}
      {events.error && <ErrorNote error={events.error} onRetry={() => void events.refetch()} />}
      {events.data?.length === 0 && (
        <p className="text-sm text-fg2">{t("This server offers no pollable events.")}</p>
      )}
      {(choice.name || !!events.data?.length) && (
        <Field label={t("MCP event type")}>
          <Select
            value={choice.name}
            placeholder={t("Choose an event")}
            onChange={(name) => {
              const event = events.data?.find((type) => type.name === name);
              if (!event) return;
              const same = name === choice.name;
              update(
                { ...choice, name, connection: event.connection, definition: event.definition },
                same ? draft : "{}",
                eventFields(event.input_schema).required,
              );
            }}
            options={(events.data ?? (choice.name ? [{ name: choice.name }] : [])).map((event) => ({
              value: event.name,
              label: "title" in event && event.title ? `${event.title} · ${event.name}` : event.name,
            }))}
          />
        </Field>
      )}
      {choice.name && (
        <>
          {selected &&
            (selected.connection !== choice.connection || selected.definition !== choice.definition) && (
              <Button
                onClick={() =>
                  update(
                    { ...choice, connection: selected.connection, definition: selected.definition },
                    draft,
                    required,
                  )
                }
              >
                {t("Review this event again")}
              </Button>
            )}
          <Field label={t("Event arguments in JSON")} optional={required.length === 0}>
            <Textarea value={draft} onChange={(e) => update(choice, e.target.value, required)} />
          </Field>
          {required.length ? (
            <p className="text-sm text-fg2">
              {t("Required arguments · {names}", { names: required.join(", ") })}
            </p>
          ) : fields.length ? (
            <p className="text-sm text-fg2">
              {t("Available arguments · {names}", { names: fields.join(", ") })}
            </p>
          ) : null}
          {selected && fields.length > 0 && (
            <details className="text-sm">
              <summary>{t("Event argument schema")}</summary>
              <pre className="mt-2 whitespace-pre-wrap wrap-anywhere">
                {JSON.stringify(selected.input_schema, null, 2)}
              </pre>
            </details>
          )}
          {invalid && (
            <p role="status" className="text-sm text-fg2">
              {t("Enter a JSON object with the required arguments.")}
            </p>
          )}
        </>
      )}
    </div>
  );
}

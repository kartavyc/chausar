import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { RoutineCheck } from "@/contracts";
import { asError, type EngineError, useEngine, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Select, Textarea } from "@/kit";

type EventType = {
  name: string;
  title?: string | null;
  input_schema: { required?: string[]; properties?: Record<string, unknown> };
  connection: string;
  definition: string;
};
type EventServer = { id: string; title: string; address: string };
type Watch = Omit<EventType, "title" | "input_schema"> & {
  server_id: string;
  arguments: Record<string, unknown>;
};
export type EventCheck = RoutineCheck & { mcp_event?: Watch | null };
export const eventWatch = (check?: RoutineCheck | null) => (check as EventCheck | null)?.mcp_event;

export function emptyWatch(server_id = ""): Watch {
  return { server_id, name: "", connection: "", definition: "", arguments: {} };
}

export function useEventDiscovery() {
  return useHas("mcp.event_servers" as never);
}

// The engine generates the full contracts at build time. Keep these two
// lookups usable with a UI checkout that has the previous generated file.
function useEventQuery<T>(op: "mcp.event_servers" | "mcp.event_types", id?: string) {
  const engine = useEngine();
  const { id: workspace } = useWorkspace();
  return useQuery<T, EngineError>({
    queryKey: [op, workspace, id],
    queryFn: async ({ signal }) => {
      try {
        return (await engine.call(op as never, (id ? { id } : {}) as never, { workspace, signal })) as T;
      } catch (error) {
        throw asError(error);
      }
    },
    enabled: op === "mcp.event_servers",
    retry: false,
    meta: { topics: ["mcp_servers"] },
  });
}

export function McpEventPicker({ watch, change }: { watch: Watch; change: (watch: Watch) => void }) {
  const servers = useEventQuery<EventServer[]>("mcp.event_servers");
  const events = useEventQuery<EventType[]>("mcp.event_types", watch.server_id);
  const [choice, setChoice] = useState(watch);
  const [draft, setDraft] = useState(JSON.stringify(watch.arguments, null, 2));
  const [invalid, setInvalid] = useState(false);
  const selected = events.data?.find((type) => type.name === choice.name);
  const required = selected?.input_schema.required ?? [];
  const fields = Object.keys(selected?.input_schema.properties ?? {});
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
                event.input_schema.required ?? [],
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

/** Inspect a server's own library. Listing, opening a file and filling out a prompt are
 * separate user actions. No part of the server response becomes a link or a chat message. */
import { BookOpen, MessageSquareText } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { asError, type EngineError, useCall, useHasAll } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, List, Row, SearchField, Section, Textarea, Waiting } from "@/kit";
import { useCan } from "@/shell/role";

type Kind = "resources" | "prompts";
type Argument = { name: string; description?: string; required: boolean };
type Item = { key: string; title: string; description?: string; args: Argument[] };
const record = (v: unknown): Record<string, unknown> =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};
const string = (v: unknown) => (typeof v === "string" && v.trim() ? v : undefined);

// These operations return JSON from outside Chausar. Never silently omit a required argument.
function catalog(value: unknown, kind: Kind): Item[] | null {
  if (!Array.isArray(value)) return null;
  const items = new Map<string, Item>();
  for (const raw of value) {
    const row = record(raw);
    const key = string(kind === "resources" ? row.uri : row.name);
    if (!key || items.has(key)) return null;
    const args: Argument[] = [];
    if (kind === "prompts" && row.arguments != null) {
      if (!Array.isArray(row.arguments)) return null;
      const seen = new Set<string>();
      for (const a of row.arguments) {
        const field = record(a);
        const name = string(field.name);
        if (!name || seen.has(name) || (field.required != null && typeof field.required !== "boolean"))
          return null;
        seen.add(name);
        args.push({ name, description: string(field.description), required: field.required === true });
      }
    }
    items.set(key, {
      key,
      title: string(row.title) ?? string(row.name) ?? key,
      description: string(row.description),
      args,
    });
  }
  return Array.from(items.values());
}

type Request =
  | { state: "idle" | "pending" }
  | { state: "error"; error: Pick<EngineError, "message" | "recovery"> }
  | { state: "done"; value: unknown };

function useRequest() {
  const [request, set] = useState<Request>({ state: "idle" });
  const current = useRef<AbortController | null>(null);
  useEffect(() => () => current.current?.abort(), []);
  function reset() {
    current.current?.abort();
    current.current = null;
    set({ state: "idle" });
  }
  async function start(action: (signal: AbortSignal) => Promise<unknown>) {
    current.current?.abort();
    const controller = new AbortController();
    current.current = controller;
    set({ state: "pending" });
    const timer = setTimeout(() => {
      if (controller.signal.aborted) return;
      controller.abort();
      set({ state: "error", error: { message: t("The server took too long to reply. Try again.") } });
    }, 45_000);
    try {
      const reply = await action(controller.signal);
      if (!controller.signal.aborted) set({ state: "done", value: record(reply).result });
    } catch (e) {
      if (!controller.signal.aborted) set({ state: "error", error: asError(e) });
    } finally {
      clearTimeout(timer);
    }
  }
  return { request, start, reset };
}

// Read only on the owner's explicit request, outside the shared query cache.
export function Output({ id }: { id: string }) {
  const call = useCall();
  const { request, start, reset } = useRequest();
  const open = request.state === "done";
  const show = () => void start(async (signal) => ({ result: await call("mcp.output", { id }, signal) }));
  const lines = open && Array.isArray(request.value) ? request.value.flatMap(outputHint) : [];
  return (
    <div className="space-y-2">
      <Button size="sm" busy={request.state === "pending"} onClick={open ? reset : show}>
        {open ? t("Hide server output") : t("Show server output")}
      </Button>
      {request.state === "error" && (
        <ErrorNote error={{ message: t("Could not read the server output summary. Try again.") }} />
      )}
      {open &&
        (!Array.isArray(request.value) || !request.value.every((line) => typeof line === "string") ? (
          <Invalid />
        ) : lines.length ? (
          <ul aria-label={t("Server output summary")} className="list-disc space-y-1 pl-5 text-sm">
            {lines.map((line, index) => (
              <li key={index}>{line}</li>
            ))}
          </ul>
        ) : (
          <p role="status" className="text-fg2">
            {t("No recent output.")}
          </p>
        ))}
    </div>
  );
}

// Older engines can return raw process text from this operation.
function outputHint(line: unknown): string[] {
  switch (line) {
    case "The program reported a missing dependency.":
      return [t("The program reported a missing dependency. Check its installation instructions.")];
    case "The program reported a permission problem.":
      return [t("The program reported a permission problem. Check its file and folder permissions.")];
    case "The program reported a missing file.":
      return [t("The program reported a missing file. Check the working folder and arguments.")];
    case "The program reported that an address is already in use.":
      return [
        t("The program reported that an address is already in use. Check whether another copy is running."),
      ];
    case "The program produced no error output during startup.":
      return [
        t(
          "The program produced no error output during startup. Check whether it is waiting for input or sign-in.",
        ),
      ];
    case "The program wrote to its error output.":
      return [t("The program wrote to its error output.")];
    default:
      return [];
  }
}

export function ServerLibrary({ id }: { id: string }) {
  const call = useCall();
  const can = useCan();
  const resources =
    useHasAll(["mcp.resources", "mcp.read_resource"]) && can("mcp.resources") && can("mcp.read_resource");
  const prompts = useHasAll(["mcp.prompts", "mcp.get_prompt"]) && can("mcp.prompts") && can("mcp.get_prompt");
  const [kind, setKind] = useState<Kind | null>(null);
  const [query, setQuery] = useState("");
  const [selected, select] = useState<Item | null>(null);
  const { request, start } = useRequest();
  const preview = useRequest();
  if (!resources && !prompts) return null;
  function list(next: Kind) {
    preview.reset();
    select(null);
    setQuery("");
    setKind(next);
    void start((signal) => call(next === "resources" ? "mcp.resources" : "mcp.prompts", { id }, signal));
  }
  function read(item: Item) {
    select(item);
    if (kind === "resources")
      void preview.start((signal) => call("mcp.read_resource", { id, uri: item.key }, signal));
  }
  const items = kind && request.state === "done" ? catalog(request.value, kind) : null;
  const filtered = items?.filter((i) =>
    [i.title, i.description, i.key].join(" ").toLowerCase().includes(query.trim().toLowerCase()),
  );
  return (
    <Section title={t("Server library")} className="mb-0">
      <p className="mb-3 text-sm text-fg2">
        {t("Preview text from this server. Chausar does not run it or share it with agents.")}
      </p>
      <div className="mb-2 flex flex-wrap gap-2">
        {resources && (
          <Button
            size="sm"
            icon={BookOpen}
            aria-pressed={kind === "resources"}
            kind={kind === "resources" ? "primary" : "plain"}
            busy={kind === "resources" && request.state === "pending"}
            onClick={() => list("resources")}
          >
            {t("Resources")}
          </Button>
        )}
        {prompts && (
          <Button
            size="sm"
            icon={MessageSquareText}
            aria-pressed={kind === "prompts"}
            kind={kind === "prompts" ? "primary" : "plain"}
            busy={kind === "prompts" && request.state === "pending"}
            onClick={() => list("prompts")}
          >
            {t("Prompts")}
          </Button>
        )}
      </div>
      {request.state === "pending" && <Waiting rows={2} />}
      {kind && request.state === "error" && <ErrorNote error={request.error} onRetry={() => list(kind)} />}
      {kind &&
        request.state === "done" &&
        (!items ? (
          <Invalid />
        ) : !items.length ? (
          <p role="status" className="text-fg2">
            {kind === "resources" ? t("This server lists no resources.") : t("This server lists no prompts.")}
          </p>
        ) : (
          <>
            {items.length > 5 && (
              <SearchField value={query} onChange={setQuery} placeholder={t("Search this list")} />
            )}
            {!filtered?.length && <p className="text-sm text-mute">{t("Nothing matches your search.")}</p>}
            <List className="max-h-56 overflow-y-auto overflow-x-hidden px-2">
              {filtered?.map((item) => (
                <Row
                  key={item.key}
                  selected={selected?.key === item.key}
                  title={item.title}
                  sub={item.description ?? (item.key !== item.title ? item.key : undefined)}
                  onOpen={() => read(item)}
                />
              ))}
            </List>
            {selected && (
              <div className="mt-2 space-y-3 rounded-md border border-line p-3 wrap-anywhere">
                <h3 className="font-medium">{selected.title}</h3>
                {selected.key !== selected.title && <p className="text-sm text-mute">{selected.key}</p>}
                {selected.description && <p className="text-sm text-fg2">{selected.description}</p>}
                {kind === "resources" ? (
                  <Preview request={preview.request} kind={kind} retry={() => read(selected)} />
                ) : (
                  <Prompt key={selected.key} id={id} item={selected} />
                )}
              </div>
            )}
          </>
        ))}
    </Section>
  );
}

function Prompt({ id, item }: { id: string; item: Item }) {
  const call = useCall();
  const [fields, setFields] = useState(new Map<string, string>());
  const { start, request, reset } = useRequest();
  const pending = request.state === "pending";
  const missing = item.args.some((a) => a.required && !fields.get(a.name)?.trim());
  const submit = () => {
    if (pending || missing) return;
    const args = Object.fromEntries(Array.from(fields).filter(([, v]) => v.trim()));
    void start((signal) => call("mcp.get_prompt", { id, name: item.key, arguments: args }, signal));
  };
  return (
    <>
      <form
        className="space-y-3"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        {item.args.length > 0 && (
          <p className="text-sm text-fg2">
            {t("Preview sends these answers to this server. Leave out passwords and keys.")}
          </p>
        )}
        {item.args.map((a) => (
          <Field key={a.name} label={a.name} hint={a.description} optional={!a.required}>
            <Textarea
              required={a.required}
              autoComplete="off"
              rows={1}
              maxRows={5}
              readOnly={pending}
              value={fields.get(a.name) ?? ""}
              onChange={(e) => {
                reset();
                setFields(new Map(fields).set(a.name, e.target.value));
              }}
            />
          </Field>
        ))}
        <Button kind="primary" type="submit" disabled={missing} busy={pending}>
          {t("Preview prompt")}
        </Button>
      </form>
      <Preview kind="prompts" request={request} retry={submit} />
    </>
  );
}

const Invalid = () => (
  <p role="alert" className="text-fail">
    {t("This server sent a reply Chausar cannot read.")}
  </p>
);
function Preview({ kind, request, retry }: { kind: Kind; request: Request; retry: () => void }) {
  const result = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (request.state === "done") result.current?.scrollIntoView({ block: "nearest" });
  }, [request]);
  if (request.state === "pending") return <Waiting rows={2} />;
  if (request.state === "error") return <ErrorNote error={request.error} onRetry={retry} />;
  if (request.state !== "done") return null;
  const prompt = kind === "prompts";
  const parts = record(request.value)[prompt ? "messages" : "contents"];
  if (!Array.isArray(parts)) return <Invalid />;
  return (
    <div
      ref={result}
      role="region"
      aria-label={t("Text preview")}
      aria-live="polite"
      className="max-h-80 space-y-2 overflow-y-auto"
    >
      {!parts.length && <p className="text-sm text-mute">{t("This response is empty.")}</p>}
      {parts.map((value, i) => {
        const part = record(value);
        const content = prompt ? record(part.content) : part;
        const field = content.type === "resource" ? record(content.resource) : content;
        const label = prompt ? string(part.role) : string(field.uri);
        return (
          <div key={i} className="rounded-md bg-wash p-2.5">
            {label && <p className="mb-1 text-xs font-medium text-mute">{label}</p>}
            {typeof field.text === "string" ? (
              <p className="whitespace-pre-wrap">{field.text || t("This response is empty.")}</p>
            ) : (
              <p className="text-sm text-mute">{t("Only text can be previewed here.")}</p>
            )}
          </div>
        );
      })}
    </div>
  );
}

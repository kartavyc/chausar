import { useState } from "react";
import type { App, McpImport, McpServer } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Select, toast } from "@/kit";
import { openPanel } from "@/shell/panel";

import { AppMark } from "./app-mark";
import { BrowserConnect } from "./browser-connect";
import { browserRoute } from "./browser-route";
import { directServer, matchingServers, type Destination } from "./catalog";
export type { Destination } from "./catalog";

export function AppOption({
  destination: d,
  servers,
  onClose,
  onChoose,
  publicResult = false,
  card = false,
}: {
  destination: Destination;
  servers: McpServer[];
  onClose: () => void;
  onChoose: (d: Destination) => void;
  publicResult?: boolean;
  card?: boolean;
}) {
  const namedAccounts = useHas("mcp.add_account");
  const route = publicResult ? null : browserRoute(d);
  const existing = servers.filter(
    (s) =>
      s.state !== "removed" &&
      !s.account_of &&
      s.transport.kind === "http" &&
      s.transport.url.replace(/\/$/, "") === d.url.replace(/\/$/, ""),
  );
  return (
    <div
      className={
        card
          ? "flex min-w-0 flex-wrap items-center gap-2 rounded-xl border border-line bg-surface p-4"
          : "flex flex-wrap items-center justify-between gap-2 border-b border-line py-3"
      }
    >
      <div className={card ? "mb-1 flex min-w-0 basis-full items-center gap-3" : "min-w-0 flex-1 basis-48"}>
        {card && !publicResult && <AppMark id={d.name.toLowerCase()} />}
        <div className="min-w-0 break-words">
          <div className="font-medium">{d.name}</div>
          <div className="break-all text-xs text-mute">{d.url}</div>
        </div>
      </div>
      {route && <BrowserConnect compact route={route} onLeave={onClose} />}
      {existing.map((s) => (
        <Button
          key={s.id}
          size="sm"
          onClick={() => {
            onClose();
            openPanel("mcp", s.id);
          }}
        >
          {s.title}
        </Button>
      ))}
      <Button
        size="sm"
        kind={route ? "ghost" : "plain"}
        aria-label={!existing.length && route ? t("Set up {name}", { name: d.name }) : undefined}
        onClick={() => {
          if (existing[0] && namedAccounts) {
            onClose();
            openPanel("mcp", existing[0].id + ":account");
            return;
          }
          onChoose(existing.length ? { ...d, name: d.name + " " + (existing.length + 1) } : d);
        }}
      >
        {existing.length
          ? t("Add another account")
          : route
            ? t("Advanced")
            : t("Set up {name}", { name: d.name })}
      </Button>
    </div>
  );
}
export function Directory({
  onClose,
  onChoose,
  servers,
  initial,
}: {
  onClose: () => void;
  onChoose: (d: Destination) => void;
  servers: McpServer[];
  initial: string;
}) {
  const [term, setTerm] = useState(initial);
  const lookup = useAction("mcp.directory", { quiet: true });
  const canSearch = useHas("mcp.directory");
  const query = term.trim();
  const direct = directServer(query);
  const local = direct ? [direct] : matchingServers(query);
  const safeSearch =
    query.length > 0 &&
    query.length <= 120 &&
    !/[:@/?#=&]/.test(query) &&
    !/(?:\b(?:sk-|ghp_|github_pat_|xox[baprs]-|Bearer\s)|[a-zA-Z0-9_-]{32})/i.test(query);
  const groups = Array.from(new Set(local.map((item) => item.group)));
  const headings: Record<string, string> = {
    "Connected apps": t("App catalogs"),
    Documentation: t("Documentation"),
    "Team apps": t("Team apps"),
    Research: t("Research tools"),
    "Developer tools": t("Developer tools"),
  };
  const found = lookup.data?.entries ?? [];
  const more = lookup.data?.cursor;
  const choose = (d: Destination, publicResult = false) => (
    <AppOption
      key={d.url}
      destination={d}
      servers={servers}
      onClose={onClose}
      onChoose={onChoose}
      publicResult={publicResult}
    />
  );
  return (
    <Dialog open onOpenChange={(v) => !v && onClose()} title={t("Browse MCP servers")}>
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (canSearch && safeSearch && !lookup.isPending) lookup.mutate({ query });
        }}
      >
        <Field label={t("Find an app")}>
          <Input
            value={term}
            maxLength={120}
            onChange={(e) => {
              lookup.reset();
              setTerm(e.target.value);
            }}
            autoFocus
            autoComplete="off"
          />
        </Field>
        {!query && (
          <Button type="button" onClick={() => onChoose({ name: "T3 Code", url: "" })}>
            {t("Connect T3 Code")}
          </Button>
        )}
        {canSearch && !direct && (
          <>
            <p className="text-sm text-mute">
              {t(
                "Only a public search sends the app name to registry.modelcontextprotocol.io. Check the address before sharing access.",
              )}
            </p>
            <Button type="submit" busy={lookup.isPending} disabled={!safeSearch}>
              {t("Search public MCP directory")}
            </Button>
          </>
        )}
      </form>
      {lookup.error && <ErrorNote error={lookup.error} />}
      {lookup.data && (
        <section className="mt-4">
          <h3 className="font-medium">{t("Public listings")}</h3>
          <p className="text-sm text-fg2">
            {t("Public results are unreviewed. Confirm the service address before connecting.")}
          </p>
          {found.length ? (
            found.map((d) => choose(d, true))
          ) : (
            <p>{t("No compatible web servers on this page.")}</p>
          )}
          {more && (
            <Button onClick={() => lookup.mutate({ query, cursor: more })}>{t("Next results")}</Button>
          )}
        </section>
      )}
      {local.length > 0 && (
        <section className="mt-4">
          {groups.map((group) => (
            <div key={group ?? "local"}>
              <h3 className="font-medium mt-4">{group ? headings[group] : t("Quick setup")}</h3>
              {group === "Connected apps" && (
                <p className="text-sm text-mute">
                  {t(
                    "Choose the apps you want to share when you sign in. Each service sets its own limits and charges.",
                  )}
                </p>
              )}
              {local.filter((item) => item.group === group).map((d) => choose(d))}
            </div>
          ))}
        </section>
      )}
    </Dialog>
  );
}

type Source = App | "file";
const apps = [
  { value: "claude_desktop", label: "Claude Desktop" },
  { value: "claude_code", label: "Claude Code" },
  { value: "cursor", label: "Cursor" },
  { value: "vs_code", label: "VS Code" },
  { value: "windsurf", label: "Windsurf" },
] as const;
export function ImportServers({ onClose }: { onClose: () => void }) {
  const [app, setApp] = useState<Source>("claude_desktop");
  const [path, setPath] = useState("");
  const [names, select] = useState<string[]>([]);
  const preview = useAction("mcp.import", { quiet: true });
  const save = useAction("mcp.import", {
    quiet: true,
    onSuccess: (rows) => {
      const n = rows.filter((r) => r.added).length;
      toast(
        n ? t("Added {n}. Open each server to check its tools.", { n }) : t("No new servers were added."),
      );
      onClose();
    },
  });
  const input: McpImport = app === "file" ? { path: path.trim() } : { app };
  function reset() {
    select([]);
    preview.reset();
    save.reset();
  }
  return (
    <Dialog open title={t("Import MCP settings")} onOpenChange={(v) => !v && !save.isPending && onClose()}>
      <div className="flex flex-col gap-4">
        <p>
          {t(
            "Reads settings on the computer running Chausar. Only the servers you select are added. Programs can access your files. Choose only ones you trust.",
          )}
        </p>
        <Field label={t("Read settings from")}>
          <Select<Source>
            disabled={save.isPending}
            value={app}
            options={[...apps, { value: "file", label: t("A settings file") }]}
            onChange={(x) => {
              reset();
              setApp(x);
            }}
          />
        </Field>
        {app === "file" && (
          <Field label={t("Full path to the settings file")}>
            <Input
              disabled={save.isPending}
              autoComplete="off"
              value={path}
              onChange={(e) => {
                reset();
                setPath(e.target.value);
              }}
            />
          </Field>
        )}
        <Button
          disabled={save.isPending || (app === "file" && !path.trim())}
          busy={preview.isPending}
          onClick={() => {
            reset();
            preview.mutate({ ...input, preview: true });
          }}
        >
          {t("Preview servers")}
        </Button>
        {preview.error && <ErrorNote error={preview.error} />}
        {preview.data?.length === 0 && <p>{t("No enabled servers found in these settings.")}</p>}
        {preview.data?.map((s) => (
          <div key={s.name}>
            <Checkbox
              label={s.name}
              disabled={s.exists || save.isPending}
              checked={names.includes(s.name)}
              onChange={(v) => select((old) => (v ? [...old, s.name] : old.filter((x) => x !== s.name)))}
            />
            <p className="break-all pl-6 text-sm text-mute">
              {s.target} {s.exists ? t("Already added") : null}
            </p>
            {s.kind === "sse" && <p className="pl-6 text-sm text-mute">{t("Legacy HTTP + SSE")}</p>}
            {!!s.secrets.length && (
              <p className="break-all pl-6 text-sm text-mute">
                {t("Private values to import: {keys}", { keys: s.secrets.join(", ") })}
              </p>
            )}
          </div>
        ))}
        {save.error && <ErrorNote error={save.error} />}
        {!!preview.data?.length && (
          <Button
            kind="primary"
            disabled={!names.length}
            busy={save.isPending}
            onClick={() => {
              if (names.length) save.mutate({ ...input, names, preview: false });
            }}
          >
            {t("Import selected")}
          </Button>
        )}
      </div>
    </Dialog>
  );
}

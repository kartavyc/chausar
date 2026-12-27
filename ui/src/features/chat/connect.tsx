import { Plug } from "lucide-react";
import { useState } from "react";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, Load, Row, List, SearchField, StateLabel } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { Directory, type Destination } from "@/features/connections/directory";
import { directServer, matchingServers } from "@/features/connections/catalog";
import { Add } from "@/features/connections/servers";

/** A suggestion never sends the draft to a server. Only pass a short app name into the picker. */
export function ChatConnections({ text, sent = false }: { text: string; sent?: boolean }) {
  const owner = useOwner();
  const available = useHas("connectors.list");
  const [initial, setInitial] = useState<string | null>(null);
  if (!owner || !available) return null;
  const name =
    /^(?:please +)?(?:connect|link|set up|sign in to) +(?:(?:my|our|the) +)?([\p{L}\d][\p{L}\d .-]{0,38}?)(?: +account)?[?!.]?$/iu
      .exec(text.trim())?.[1]
      ?.trim();
  const target = directServer(text);
  const request = target ? text.trim() : name;
  if (sent && !request) return null;
  return (
    <>
      {request ? (
        <Button
          size="sm"
          kind="ghost"
          icon={Plug}
          className={sent ? "mt-1" : "narrow:hidden"}
          onClick={() => setInitial(request)}
        >
          {t("Connect an app")}
        </Button>
      ) : (
        <IconButton icon={Plug} label={t("Connect an app")} onClick={() => setInitial("")} />
      )}
      {request && !sent && (
        <span className="hidden narrow:inline-flex">
          <IconButton icon={Plug} label={t("Connect an app")} onClick={() => setInitial(request)} />
        </span>
      )}
      {initial !== null && <ConnectionPicker initial={initial} onClose={() => setInitial(null)} />}
    </>
  );
}

export function ConnectionPicker({ initial, onClose }: { initial: string; onClose: () => void }) {
  const [query, setQuery] = useState(initial);
  const [browse, setBrowse] = useState(false);
  const [adding, setAdding] = useState<Destination | null>(null);
  const list = useOp("connectors.list", {});
  const has = useHas("mcp.list");
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"], enabled: has });
  const q = query.toLowerCase().trim();
  const matches = (name: string) => name.toLowerCase().includes(q);
  const direct = directServer(initial);
  if (direct && has) return <Add initial={direct} onClose={onClose} />;
  if (adding) return <Add initial={adding} onClose={onClose} />;
  if (browse)
    return (
      <Directory
        servers={servers.data ?? []}
        initial={query.trim()}
        onClose={() => setBrowse(false)}
        onChoose={setAdding}
      />
    );
  return (
    <Dialog open title={t("Connect an app")} onOpenChange={(o) => !o && onClose()}>
      <div className="space-y-3">
        <SearchField
          aria-label={t("Find an app")}
          placeholder={t("Find an app")}
          value={query}
          onChange={setQuery}
        />
        <div className="max-h-[48vh] overflow-y-auto">
          <Load query={list}>
            {({ connectors }) => {
              const apps = connectors.filter((c) => c.needs_account && (matches(c.name) || matches(c.id)));
              const tools = (servers.data ?? []).filter((s) => matches(s.title) || matches(s.name));
              const quick =
                has && q
                  ? matchingServers(q).filter(
                      (d) => !tools.some((s) => s.transport.kind === "http" && s.transport.url === d.url),
                    )
                  : [];
              if (!apps.length && !tools.length && !quick.length)
                return <p className="text-fg2">{t("No matching apps here")}</p>;
              return (
                <List>
                  {apps.map((c) => (
                    <Row
                      key={c.id}
                      title={c.name}
                      meta={c.connections[0] ? <StateLabel state={c.connections[0].state} /> : t("Connect")}
                      onOpen={() => {
                        onClose();
                        openPanel("connector", c.id);
                      }}
                    />
                  ))}
                  {quick.map((d) => (
                    <Row
                      key={d.url}
                      title={d.name}
                      sub={new URL(d.url).hostname}
                      meta={t("MCP tools")}
                      onOpen={() => setAdding(d)}
                    />
                  ))}
                  {tools.map((s) => (
                    <Row
                      key={s.id}
                      title={s.title}
                      sub={t("MCP tools")}
                      onOpen={() => {
                        onClose();
                        openPanel("mcp", s.id);
                      }}
                    />
                  ))}
                </List>
              );
            }}
          </Load>
        </div>
        {has && <Button onClick={() => setBrowse(true)}>{t("Browse MCP servers")}</Button>}
      </div>
    </Dialog>
  );
}

import { Plug } from "lucide-react";
import { useState } from "react";
import { useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, Load, Row, List, SearchField, StateLabel } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { Directory, type Destination } from "@/features/connections/directory";
import { directServer, matchingServers } from "@/features/connections/catalog";
import { Add } from "@/features/connections/servers";
import { ChatConnectionReview, type ConnectionRecipient } from "./connection-review";

/** A suggestion never sends the draft to a server. Only pass a short app name into the picker. */
export function ChatConnections({
  text,
  sent = false,
  recipient,
}: {
  text: string;
  sent?: boolean;
  recipient?: ConnectionRecipient;
}) {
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
  if (!request) return null;
  return (
    <>
      <Button
        size="sm"
        kind="ghost"
        icon={Plug}
        className={sent ? "mt-1" : "narrow:hidden"}
        onClick={() => setInitial(request)}
      >
        {t("Connect an app")}
      </Button>
      {!sent && (
        <span className="hidden narrow:inline-flex">
          <IconButton icon={Plug} label={t("Connect an app")} onClick={() => setInitial(request)} />
        </span>
      )}
      {initial !== null && (
        <ConnectionPicker initial={initial} recipient={recipient} onClose={() => setInitial(null)} />
      )}
    </>
  );
}

type PickerProps = {
  initial: string;
  onClose: () => void;
  recipient?: ConnectionRecipient;
  returnTo?: React.RefObject<HTMLElement | null>;
};

export function ConnectionPicker(props: PickerProps) {
  const workspace = useWorkspace();
  const engine = useCurrentServer();
  const owner = useOwner();
  const agent = props.recipient?.agent.id;
  const chat = props.recipient?.chat?.id;
  const [origin] = useState(() => ({ engine, workspace: workspace.id, agent, chat }));
  if (
    !owner ||
    origin.engine !== engine ||
    origin.workspace !== workspace.id ||
    origin.agent !== agent ||
    origin.chat !== chat
  )
    return null;
  return <Picker {...props} />;
}

function Picker({ initial, onClose, recipient, returnTo }: PickerProps) {
  const [query, setQuery] = useState(initial);
  const [browse, setBrowse] = useState(false);
  const [adding, setAdding] = useState<Destination | null>(null);
  const [review, setReview] = useState<string>();
  const list = useOp("connectors.list", {});
  const has = useHas("mcp.list");
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"], enabled: has });
  const workspace = useWorkspace().id;
  const q = query.toLowerCase().trim();
  const matches = (name: string) => name.toLowerCase().includes(q);
  const direct = directServer(initial);
  if (review && recipient)
    return <ChatConnectionReview id={review} recipient={recipient} onClose={onClose} />;
  const destination = adding ?? (has ? direct : null);
  if (destination)
    return (
      <Add
        initial={destination}
        onClose={onClose}
        onAdded={
          recipient
            ? (server) => {
                if (server.workspace_id === workspace) setReview(server.id);
                else onClose();
              }
            : undefined
        }
      />
    );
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
    <Dialog open returnTo={returnTo} title={t("Connect an app")} onOpenChange={(o) => !o && onClose()}>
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

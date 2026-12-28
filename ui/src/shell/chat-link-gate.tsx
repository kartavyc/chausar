import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useId, useState } from "react";
import { type Conversation, EngineProvider, asError, useEngine, useStatus } from "@/engine";
import type { Workspace } from "@/contracts";
import { type ChatLink, resolveChatLink } from "@/engine/chat-link";
import { canConnect } from "@/engine/network";
import { type Server, selectComputer } from "@/engine/servers";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { Attempt, ConnectionHelp } from "./connection";
import { go } from "./router";

type OpenLink = (workspace: Workspace, archived?: Conversation) => ReactNode;

export function ChatLinkGate({
  target,
  current,
  saved,
  children,
}: {
  target: ChatLink | null;
  current: Server | null;
  saved: Server[];
  children: OpenLink;
}) {
  if (!target) return <Unavailable />;
  // A shared address names a computer, never one of its other logins.
  const server =
    current?.url === target.server
      ? current
      : saved.find((server) => !server.login && server.url === target.server && server.token);
  if (!server || !canConnect(server.url)) return <Unavailable />;
  if (current?.url !== server.url || current.token !== server.token) {
    // A web page can only use its own origin. Desktop asks before moving to a saved computer.
    if (!window.__CHAUSAR__) return <Unavailable />;
    return (
      <LinkPage
        title={t("Open link on another computer?")}
        action={
          <Button kind="primary" onClick={() => selectComputer(server)}>
            {t("Open on {name}", { name: server.name })}
          </Button>
        }
      />
    );
  }
  return (
    <EngineProvider key={server.id} server={server}>
      <ConnectedLink target={target}>{children}</ConnectedLink>
    </EngineProvider>
  );
}

function ConnectedLink({ target, children }: { target: ChatLink; children: OpenLink }) {
  const engine = useEngine();
  const status = useStatus();
  const [connection, setConnection] = useState({ status, revision: 0 });
  if (connection.status !== status) setConnection({ status, revision: connection.revision + 1 });
  if (status.state === "denied") return <Unavailable />;
  if (status.state === "connecting")
    return (
      <LinkPage
        title={t("This link will open when Chausar connects")}
        action={<Button onClick={engine.retryNow}>{t("Try now")}</Button>}
      >
        <ConnectionHelp />
        <Attempt status={status} />
      </LinkPage>
    );
  return (
    <VerifiedLink
      key={JSON.stringify([connection.revision, target.workspace, target.agent, target.conversation])}
      target={target}
    >
      {children}
    </VerifiedLink>
  );
}

function VerifiedLink({ target, children }: { target: ChatLink; children: OpenLink }) {
  const engine = useEngine();
  const visit = useId();
  const { workspace, agent, conversation } = target;
  const link = useQuery({
    // Cached data from a normal view or a previous connection cannot verify this visit.
    queryKey: ["chat-link", visit, workspace, agent, conversation],
    gcTime: 0,
    meta: { topics: ["workspaces", "agents", "conversations", "devices"] },
    queryFn: ({ signal }) => resolveChatLink(engine, target, signal),
  });
  if (link.isPending) return <LinkPage title={t("Checking access to this link")} />;
  if (link.error || !link.data) {
    const retry = link.error && ["unavailable", "timeout", "uncertain"].includes(asError(link.error).code);
    return <Unavailable retry={retry ? () => void link.refetch() : undefined} />;
  }
  return children(link.data.workspace, link.data.archived);
}

function Unavailable({ retry }: { retry?: () => void }) {
  return (
    <LinkPage
      title={t("This link is unavailable")}
      action={retry && <Button onClick={retry}>{t("Try again")}</Button>}
    >
      {t("Check that you have access to the chat or agent on the computer that holds it.")}
    </LinkPage>
  );
}

function LinkPage({ title, children, action }: { title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <main className="flex h-full flex-col justify-center" aria-live="polite">
      <div className="mx-auto grid max-w-sm gap-3 px-6 text-center">
        <h1 className="font-medium">{title}</h1>
        <div className="grid gap-1 text-sm text-fg2">{children}</div>
        <div className="flex flex-wrap justify-center gap-2">
          {action}
          <Button onClick={() => go("/", { replace: true })}>{t("Go to Home")}</Button>
        </div>
      </div>
    </main>
  );
}

import { ArrowUpRight } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { McpServer } from "@/contracts";
import { useCall, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Waiting } from "@/kit";
import { browserRoute, checkedLogin, githubMcp } from "./browser-route";
import type { useSignInReturn } from "./sign-in-return";
import { preset } from "./plugin-folder";
import type { PluginPlan } from "./plugin-file";

type Pending = { id: string; link?: URL; expires?: number; opened?: boolean; busy?: boolean };

function destination(reply: unknown) {
  const raw = (reply as { open_url?: unknown } | null)?.open_url;
  if (typeof raw !== "string") return;
  try {
    const url = new URL(raw);
    if (url.protocol === "https:" && !url.username && !url.password && !url.hash && !url.port) return url;
  } catch {
    return;
  }
}

export function mayStart(s: McpServer | undefined, plan: PluginPlan, ws: string): s is McpServer {
  return (
    !!s &&
    s.workspace_id === ws &&
    s.enabled &&
    !s.restricted &&
    (!s.offered || s.offered.current) &&
    !s.account_of &&
    !s.asking &&
    s.state !== "removed" &&
    s.origin === "import:plugin" &&
    s.transport.kind === "http" &&
    s.transport.url === plan.url &&
    Object.keys(s.transport.headers ?? {}).length === 0
  );
}

// Only the owner's click requests an authorization. Never start one on render,
// when polling, or from fields in the chosen file. Discard late responses.
export function usePluginSignIn(plan: PluginPlan, handoff: ReturnType<typeof useSignInReturn>) {
  const [pending, set] = useState<Pending>();
  const ws = useWorkspace().id;
  const call = useCall();
  const live = useRef(false);
  const working = useRef(false);
  const current = useRef<Pending | undefined>(undefined);
  const active = !!pending;
  const list = useOp(
    "mcp.list",
    {},
    { enabled: active, topics: ["mcp_servers"], every: active ? 3000 : undefined },
  );
  useLayoutEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
      current.current = undefined;
    };
  }, []);
  function update(next: Pending | undefined) {
    if (!live.current) return;
    current.current = next;
    set(next);
  }
  const link = pending?.link;
  const expires = pending?.expires;
  useLayoutEffect(() => {
    if (!link || !expires) return;
    const timer = setTimeout(
      () => {
        if (current.current?.link === link) update({ id: current.current.id });
      },
      Math.max(0, expires - Date.now()),
    );
    return () => clearTimeout(timer);
  }, [link, expires]);

  async function start(id: string, reopen?: URL) {
    if (working.current || !live.current) return;
    if (!reopen) handoff.cancel();
    const deadline = reopen ? current.current?.expires : undefined;
    working.current = true;
    update({ id, busy: true });
    const read = async () => (await call("mcp.list", {})).find((s) => s.id === id);
    try {
      const server = await read();
      if (!live.current || !mayStart(server, plan, ws) || server.signed_in) return;
      if (githubMcp(plan.url)) return; // Review the device code in this account’s panel.
      const reply = reopen ? undefined : await call("mcp.sign_in", { id });
      const url = reopen ?? destination(reply);
      if (!live.current || !url) return;
      const latest = await read();
      if (!live.current || !mayStart(latest, plan, ws) || latest.signed_in) return;
      const known = preset(plan);
      const route = known && browserRoute(known);
      const trusted = route && !route.via && route.dest.url === plan.url && route.authorize;
      // For apps outside our presets, show the sign-in origin before opening
      // it, even if its host resembles one of the bundled apps.
      const automatic = !!trusted && !!checkedLogin(url.href, trusted);
      const opened = !!reopen || automatic;
      if (reopen && (!deadline || deadline <= Date.now())) return;
      update({ id, link: url, opened, expires: deadline ?? Date.now() + 600000 });
      if (!reopen) handoff.prepare(latest, reply);
      if (opened) {
        handoff.open();
        window.open(url.href, "_blank", "noopener,noreferrer");
      }
    } catch {
      // An account was already added. Never resubmit it or echo provider errors.
    } finally {
      working.current = false;
      if (current.current?.busy) update({ id });
      if (live.current) void list.refetch();
    }
  }
  return { start, active, list, pending, plan, ws };
}

export function PluginSignIn({
  login,
  open,
}: {
  login: ReturnType<typeof usePluginSignIn>;
  open: (id: string) => void;
}) {
  const { pending, list, plan, ws, start } = login;
  if (!pending) return null;
  if (pending.busy) return <Waiting />;
  const { id, link, opened } = pending;
  const server = list.data?.find((s) => s.id === id);
  const available = !list.error && mayStart(server, plan, ws);
  if (list.isLoading || (!server && list.isFetching)) return <Waiting />;
  if (list.error)
    return (
      <div role="alert" className="space-y-2">
        <p>{t("Could not check your existing connections.")}</p>
        <Button onClick={() => void list.refetch()}>{t("Try again")}</Button>
      </div>
    );
  if (!available) return <p role="alert">{t("The account changed. Review it in Connections.")}</p>;
  const signed = server.signed_in;
  return (
    <div className="space-y-3 rounded-xl border border-line p-4">
      <p className="font-medium" role="status">
        {signed ? t("Signed in") : t("Added. Sign in to finish.")}
      </p>
      {!signed && link && (
        <>
          <p className="text-fg2">
            {opened ? t("Finish in your browser") : t("Check the sign-in site before continuing.")}
          </p>
          <p dir="ltr" className="break-all font-medium">
            {link.origin}
          </p>
          <Button icon={ArrowUpRight} kind="primary" onClick={() => void start(id, link)}>
            {opened ? t("Reopen browser") : t("Continue in browser")}
          </Button>
        </>
      )}
      <div className="flex flex-wrap gap-2">
        {!signed && !link && !githubMcp(plan.url) && (
          <Button onClick={() => void start(id)}>{t("Try signing in again")}</Button>
        )}
        <Button onClick={() => open(id)}>{t("Open existing tool")}</Button>
      </div>
    </div>
  );
}

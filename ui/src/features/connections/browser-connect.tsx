import { useAppAccess } from "./app-access";
import { useEffect, useState } from "react";
import { ArrowUpRight } from "lucide-react";
import type { McpServer } from "@/contracts";
import { useAction, useOp, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Status } from "@/kit";
import { openPanel } from "@/shell/panel";
import { checkedLogin, githubDeviceUrl, type Route } from "./browser-route";
import { useSignInReturn } from "./sign-in-return";
import { usesLegacySse } from "./http-transport";

const tab = (href: string) => window.open(href, "_blank", "noopener,noreferrer");

export function BrowserConnect({
  route,
  compact = false,
  onLeave,
}: {
  route: Route;
  compact?: boolean;
  onLeave?: () => void;
}) {
  const { dest, via, authorize } = route;
  const handoff = useSignInReturn(JSON.stringify([dest.url, via]));
  const [waiting, setWaiting] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const list = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const add = useAction("mcp.add", { quiet: true });
  const login = useAction("mcp.sign_in", { quiet: true });
  const check = useAction("mcp.test", { quiet: true });
  const matches = list.data?.filter(
    (s) =>
      !s.account_of &&
      s.transport.kind === "http" &&
      !usesLegacySse(s.transport) &&
      s.transport.url.replace(/\/$/, "") === dest.url.replace(/\/$/, ""),
  );
  const server = matches?.find((s) => s.enabled && s.signed_in) ?? matches?.[0] ?? add.data;
  const blocked =
    server &&
    (!server.enabled ||
      server.asking ||
      server.transport.kind !== "http" ||
      Object.keys(server.transport.headers ?? {}).length > 0);
  // Discovery can succeed with public tools even on a service with private data.
  // Only the saved sign-in grants account access.
  const ready = server?.state === "ready" && !blocked && (!authorize || server.signed_in);
  const signed = server?.signed_in && !blocked;
  const busy = login.isPending || add.isPending || check.isPending;
  const needsLogin = authorize && !signed && !ready;
  useOp("mcp.list", {}, { topics: ["mcp_servers"], enabled: Boolean(waiting && !ready), every: 2500 });
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setWaiting(null), 600000);
    return () => clearTimeout(timer);
  }, [waiting]);

  function connect(s: McpServer) {
    if (!s.enabled || s.asking) return;
    // Device consent and the code belong to one exact account in its panel.
    if (authorize === githubDeviceUrl && !s.signed_in) {
      onLeave?.();
      openPanel("mcp", s.id);
      return;
    }
    if (!authorize || s.signed_in) {
      check.mutate({ id: s.id }, { onSuccess: () => void list.refetch() });
      return;
    }
    // The click starts registration. Only a still-mounted button may launch a provider tab.
    login.mutate(
      { id: s.id },
      {
        onSuccess: (answer) => {
          const url = checkedLogin((answer as { open_url?: unknown } | null)?.open_url, authorize);
          if (!url) {
            setInvalid(true);
            return;
          }
          setWaiting(url);
          handoff.prepare(s, answer);
          handoff.open();
          tab(url);
        },
      },
    );
  }
  function begin() {
    handoff.cancel();
    setInvalid(false);
    setWaiting(null);
    if (server) return connect(server);
    add.mutate(
      { name: dest.name, transport: { kind: "http", url: dest.url, headers: {} } },
      {
        onSuccess: (s) => {
          void list.refetch();
          connect(s);
        },
      },
    );
  }
  const name = via ?? dest.name;
  const manage = () => {
    if (server) {
      onLeave?.();
      openPanel("mcp", server.id);
    }
  };
  return (
    <div className="flex min-w-0 flex-col items-start gap-2">
      {blocked ? (
        <Button size="sm" onClick={manage}>
          {t("Review {name} settings", { name: dest.name })}
        </Button>
      ) : ready && via && signed ? (
        <LinkedApp key={server.id + ":" + server.updated_at + ":" + via} server={server} name={via} />
      ) : ready ? (
        <Button size="sm" onClick={manage}>
          {t("View {name} tools", { name: dest.name })}
        </Button>
      ) : list.isError ? (
        <Button onClick={() => void list.refetch()}>{t("Try again")}</Button>
      ) : waiting && needsLogin ? (
        <>
          <Status tone="working">{t("Finish in your browser")}</Status>
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={() => tab(waiting)}>
              {t("Reopen browser")}
            </Button>
            <Button size="sm" kind="ghost" onClick={begin}>
              {t("Start over")}
            </Button>
          </div>
        </>
      ) : (
        <>
          {via && !signed && (
            <p className="text-sm text-fg2">
              {t(
                "For chat, sign in to Composio and choose {name} under Apps. Chausar may also see other apps linked there.",
                { name },
              )}
            </p>
          )}
          <Button
            size={compact ? "sm" : "md"}
            kind="primary"
            busy={busy}
            disabled={!list.data}
            onClick={begin}
          >
            {signed
              ? t("Check {name} tools", { name: dest.name })
              : !authorize
                ? t("Enable {name}", { name })
                : t("Connect {name}", { name })}
            {needsLogin && authorize !== githubDeviceUrl && <ArrowUpRight size={16} />}
          </Button>
        </>
      )}
      {!compact && !via && !blocked && (
        <p className="text-sm text-fg2">
          {authorize
            ? t("Use {name} tools in chat. Direct workflows use a separate connection.", { name })
            : t("No account needed for these chat tools.")}
        </p>
      )}
      {!ready && (invalid || login.isError || add.isError || list.isError || check.isError) && (
        <p role="alert" className="text-sm text-fg2">
          {t("Couldn’t connect to {name}. Try again or review the connection settings.", { name: dest.name })}
        </p>
      )}
      {!blocked && !ready && server && (login.isError || check.isError) && (
        <Button size="sm" onClick={manage}>
          {t("Review {name} settings", { name: dest.name })}
        </Button>
      )}
    </div>
  );
}

// Check the service itself only on request. The catalog sign-in alone proves nothing
// about the apps behind it. Switching servers or apps discards the previous answer.
function LinkedApp({ server, name }: { server: McpServer; name: string }) {
  const supported = useHas("mcp.app_linked");
  const direct = useHas("mcp.app_sign_in") && supported;
  const access = useAppAccess();
  const [link, setLink] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const start = useAction("mcp.app_sign_in", { quiet: true });
  const check = useAction("mcp.app_linked", { quiet: true });
  const app = name === "WhatsApp Business" ? "whatsapp" : name.replaceAll(" ", "").toLowerCase();
  const input = { id: server.id, app };
  const linked = access.verified(server, name);
  const verify = () => {
    if (check.isPending || start.isPending) return;
    check.mutate(input, {
      onSuccess(value) {
        access.remember(server, name, value);
        if (value) setLink(null);
      },
      onError() {
        access.remember(server, name, false);
        setLink(null);
      },
    });
  };
  useEffect(() => {
    if (!link) return;
    const timer = window.setTimeout(() => setLink(null), 120000);
    return () => window.clearTimeout(timer);
  }, [link]);
  const { mutate, isPending } = check;
  const { remember } = access;
  useEffect(() => {
    if (!link || isPending) return;
    const run = () =>
      mutate(
        { id: server.id, app },
        {
          onSuccess(value) {
            if (value) {
              remember(server, name, true);
              setLink(null);
            }
          },
          onError() {
            setLink(null);
          },
        },
      );
    const timer = window.setTimeout(run, 5000);
    window.addEventListener("focus", run, { once: true });
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("focus", run);
    };
  }, [link, isPending, mutate, server, name, app, remember]);
  function begin() {
    check.reset();
    setInvalid(false);
    start.mutate(input, {
      onSuccess(url) {
        if (url === null) {
          verify();
          return;
        }
        if (!/^https:\/\/connect\.composio\.dev\/link\/[a-zA-Z0-9_-]{1,512}$/.test(url)) {
          setInvalid(true);
          return;
        }
        access.remember(server, name, false);
        setLink(url);
        tab(url);
        start.reset();
      },
    });
  }
  return (
    <>
      <div aria-live="polite" className="flex flex-col gap-2">
        {linked ? (
          <Status tone="done">{t("{name} is linked through Composio", { name })}</Status>
        ) : link ? (
          <Status tone="working">{t("Finish in your browser")}</Status>
        ) : (
          <>
            <p className="text-sm text-fg2">{t("Signed in to Composio")}</p>
            {check.isSuccess && !check.data && (
              <Status tone="needs">{t("{name} is not linked yet", { name })}</Status>
            )}
            <p className="text-sm">
              {direct && !start.isError && !invalid
                ? t("Connect {name} in your browser to use it in chat.", { name })
                : t("Choose {name} under Apps in Composio, then come back and check access.", { name })}
            </p>
          </>
        )}
        {(check.isError || start.isError || invalid) && (
          <p role="alert">{t("Couldn’t verify {name}. Try again in a moment.", { name })}</p>
        )}
      </div>
      <div className="flex flex-wrap gap-2">
        {direct && !linked && !link && (
          <Button kind="primary" busy={start.isPending} disabled={check.isPending} onClick={begin}>
            {t("Connect {name}", { name })}
            <ArrowUpRight size={16} />
          </Button>
        )}
        {link && (
          <>
            <Button kind="primary" onClick={() => tab(link)}>
              {t("Reopen browser")}
            </Button>
            <Button kind="ghost" onClick={() => setLink(null)}>
              {t("Cancel")}
            </Button>
          </>
        )}
        {supported && (
          <Button busy={check.isPending} disabled={start.isPending} onClick={verify}>
            {t("Check {name} access", { name })}
          </Button>
        )}
        <Button kind="ghost" onClick={() => tab("https://connect.composio.dev/")}>
          {t("Open Composio Apps")} <ArrowUpRight size={16} />
        </Button>
      </div>
    </>
  );
}

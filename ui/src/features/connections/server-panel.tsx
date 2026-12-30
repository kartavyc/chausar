import { useEffect, useState, type ReactNode } from "react";
import type { Effect, McpAsking, McpServer, McpTool } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  confirm,
  Empty,
  ErrorNote,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  Select,
  StateLabel,
  Status,
  Switch,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { closePanel, Panel } from "@/shell/panel";
import { useMay, useOwner } from "@/shell/role";
import { Note } from "./belongs";
import { githubMcp } from "./browser-route";
import { useSignInReturn } from "./sign-in-return";
import { GitHubDevice } from "./github-device";
import { serverState, serverWords } from "./servers";
import { effectWords } from "./words";
import { ToolAccess } from "./access";
import { ServerPackage } from "./server-package";
import { ToolSelection } from "./tool-selection";
import { OfferServer } from "./workspace-offers";
import { ServerAccounts, tokenAccount } from "./server-accounts";
import { ServerLibrary, Output } from "./resources";
import { ProgramRepair } from "./program-repair";
import { usesLegacySse } from "./http-transport";
import { checkFailure, emptyTools } from "./startup-recovery";

const kinds: Effect[] = ["read", "fetch", "write", "act", "delete", "send", "publish", "spend", "admin"];
const label = (effect: Effect) =>
  effect === "fetch" ? t("Gets information from another service") : effectWords(effect);

/** One tool server: whether it is on, signed in, and what each of its tools may do. */
export default function ServerPanel({ id }: PanelProps) {
  const [serverId, intent] = id.split(":");
  return (
    <Panel title={t("Tool server")}>
      <ServerDetails id={serverId!} intent={intent} />
    </Panel>
  );
}

type ReviewAccess = (server: McpServer, tool: McpTool) => ReactNode;

export function ServerDetails({
  id,
  intent,
  reviewAccess,
}: {
  id: string;
  intent?: string;
  reviewAccess?: ReviewAccess;
}) {
  const list = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const handoff = useSignInReturn(id);
  return (
    <Load query={list}>
      {(v) => {
        const s = v.find((x) => x.id === id);
        if (s?.restricted) {
          return (
            <div className="space-y-2">
              <p className="font-medium">{s.title}</p>
              <p>{t("Personal integrations are switched off for this team.")}</p>
              <p className="text-fg2">{t("The owner can allow personal integrations in Settings.")}</p>
            </div>
          );
        }
        return s ? (
          <Detail
            key={JSON.stringify([
              s.workspace_id,
              s.id,
              s.name,
              s.enabled,
              s.state,
              s.reconnect_epoch,
              s.signed_in,
              s.asking?.seen,
              s.offered?.current,
              s.transport.kind === "http" ? s.transport.url : s.transport.command,
            ])}
            s={s}
            handoff={handoff}
            addAccount={intent === "account"}
            reconnect={intent === "reconnect"}
            servers={v}
            refresh={() => list.refetch()}
            reviewAccess={reviewAccess}
            onRemoved={reviewAccess ? () => void list.refetch() : closePanel}
          />
        ) : (
          <p>{t("This tool server no longer exists.")}</p>
        );
      }}
    </Load>
  );
}

function Detail({
  s,
  handoff,
  addAccount,
  reconnect,
  servers,
  refresh,
  reviewAccess,
  onRemoved,
}: {
  s: McpServer;
  handoff: ReturnType<typeof useSignInReturn>;
  addAccount: boolean;
  reconnect: boolean;
  servers: McpServer[];
  refresh: () => Promise<unknown>;
  reviewAccess?: ReviewAccess;
  onRemoved: () => void;
}) {
  const owner = useOwner() === true;
  const supportsCheck = useHas("mcp.test");
  const mayCheck = useMay("mcp.test");
  const mayAnswer = useHas("mcp.hand_over");
  const hasOutput = useHas("mcp.output");
  const http = s.transport.kind === "http";
  const legacy = usesLegacySse(s.transport);
  const github = s.transport.kind === "http" && !legacy && githubMcp(s.transport.url);
  const device = github && s.transport.kind === "http" && !Object.keys(s.transport.headers ?? {}).length;
  const browser = http && !tokenAccount(s) && (!github || device || s.signed_in);
  const needsLogin = (s.account_of || device) && browser && !s.signed_in;
  const [registering, setRegistering] = useState(false);
  const [signin, setSignin] = useState<URL | "expired" | "invalid" | null>(null);
  const waiting = signin instanceof URL && !s.signed_in;
  const test = useAction("mcp.test", { quiet: true, onSuccess: refresh });
  const handover = useAction("mcp.hand_over", { quiet: true, onSuccess: refresh });
  const sw = useAction("mcp.set_enabled");
  const out = useAction("mcp.sign_out");
  const remove = useAction("mcp.remove", { onSuccess: onRemoved });
  const signIn = useAction("mcp.sign_in", { quiet: true });
  const beginSignIn = () => {
    handoff.cancel();
    setSignin(null);
    // A response arriving after the panel closes must not open a browser.
    signIn.mutate(
      { id: s.id },
      {
        onSuccess: (r) => {
          const raw = (r as { open_url?: unknown } | null)?.open_url;
          let url: URL;
          try {
            url = new URL(typeof raw === "string" ? raw : "");
          } catch {
            setSignin("invalid");
            return;
          }
          if (
            url.username ||
            url.password ||
            url.hash ||
            (url.protocol !== "https:" &&
              !(url.protocol === "http:" && ["127.0.0.1", "localhost", "[::1]"].includes(url.hostname)))
          ) {
            setSignin("invalid");
            return;
          }
          handoff.prepare(s, r);
          setSignin(url);
        },
      },
    );
  };
  // The sign-in finishes in the browser; this page only asks again until it has.
  useOp("mcp.list", {}, { topics: ["mcp_servers"], every: waiting ? 3000 : undefined });
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setSignin("expired"), 600_000);
    return () => clearTimeout(timer);
  }, [waiting, signin]);
  const needsApp = signIn.error?.get("need") === "client_registration";
  const pending =
    sw.isPending ||
    handover.isPending ||
    test.isPending ||
    remove.isPending ||
    signIn.isPending ||
    out.isPending;
  const allowed = !s.offered || s.offered.current;
  const active = s.enabled && allowed;
  const available = active && !s.asking && !pending;
  // Checking an HTTP service refreshes its tools. Starting a local program,
  // changing an account or managing an offer still belongs to the owner.
  const memberCheck =
    !owner &&
    supportsCheck &&
    mayCheck &&
    http &&
    !reviewAccess &&
    !s.offered &&
    !needsLogin &&
    active &&
    !s.asking;
  const failure = owner && !waiting && !test.isPending ? checkFailure(s, test.error) : undefined;
  const retry = memberCheck && !test.isPending && !!checkFailure(s, test.error);
  const localFailure = failure && !http && s.state === "failed";
  const checked = s.state === "ready" && !failure && !retry;
  const check = () => test.mutate({ id: s.id }, { onError: refresh });
  const answer = async (asking: McpAsking, give: boolean) => {
    if (
      !give &&
      !(await confirm({
        title: t("Clear saved access for this server?"),
        about: t("This removes its saved keys and sign-in. Enter them again if you need them later."),
        action: t("Clear saved access"),
        danger: true,
      }))
    )
      return;
    test.reset();
    handover.mutate({ id: s.id, seen: asking.seen, give }, { onError: refresh });
  };
  return (
    <div className="flex flex-col gap-6">
      <div>
        <p className="text-read font-medium">{s.title}</p>
        <p className="mt-1 break-all text-fg2">
          {s.transport.kind === "http"
            ? s.transport.url
            : [s.transport.command, ...(s.transport.args ?? [])].join(" ")}
        </p>
        {legacy && <p className="text-sm text-mute">{t("Legacy HTTP + SSE")}</p>}
        <div className="mt-2 flex flex-wrap items-center gap-3">
          {s.asking && s.enabled ? (
            <Status tone="needs">{t("Needs you")}</Status>
          ) : (
            <StateLabel state={serverState(s)} words={serverWords} />
          )}
          {s.signed_in && <Status tone="done">{t("Signed in")}</Status>}
          {s.offered && !allowed && !s.offered.assigned && (
            <p className="text-fg2">
              {t("The owner took this offer back or it is unavailable on this engine.")}
            </p>
          )}
        </div>
      </div>
      {s.asking && (
        <div className="space-y-2 rounded-md border border-line p-3 wrap-anywhere">
          <p className="font-medium">{said(s.asking.sentence)}</p>
          {s.asking.unpinned && <Note tone="needs">{said(s.asking.unpinned)}</Note>}
          {owner && mayAnswer ? (
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                disabled={pending}
                busy={handover.isPending && handover.variables?.give}
                onClick={() => void answer(s.asking!, true)}
              >
                {t("Allow saved access")}
              </Button>
              <Button
                size="sm"
                disabled={pending}
                busy={handover.isPending && !handover.variables?.give}
                kind="danger"
                onClick={() => void answer(s.asking!, false)}
              >
                {t("Clear saved access")}
              </Button>
            </div>
          ) : (
            <p className="text-fg2">{t("Only the owner can decide where saved keys go.")}</p>
          )}
          {handover.error && <ErrorNote error={handover.error} />}
        </div>
      )}
      {memberCheck && (
        <div className="space-y-2">
          {test.isPending && (
            <p role="status" className="text-sm text-fg2">
              {t("Waiting for the server to list its tools.")}
            </p>
          )}
          {retry && (
            <p role="alert" className="text-sm">
              {t("The check failed. Try again or ask the owner to check the connection.")}
            </p>
          )}
          <Button size="sm" disabled={!available || waiting} busy={test.isPending} onClick={check}>
            {retry ? t("Retry check") : t("Check")}
          </Button>
        </div>
      )}
      {owner && (
        <div className="flex flex-col gap-4">
          <Switch
            checked={active}
            disabled={pending || s.offered?.assigned === false}
            onChange={(enabled) => sw.mutate({ id: s.id, enabled })}
            label={t("On")}
            hint={t("When it is off, nothing starts it and agents do not see its tools.")}
          />
          {test.isPending && (
            <p role="status" className="text-sm text-fg2">
              {http
                ? t("Waiting for the server to list its tools.")
                : t(
                    "Waiting for the program to start and list its tools. Each step can take up to 30 seconds.",
                  )}
            </p>
          )}
          {failure && <ErrorNote error={failure} className="wrap-anywhere" />}
          <div className="flex flex-wrap gap-1.5">
            {!reviewAccess && checked && (
              <OfferServer server={s} disabled={pending || waiting || !!s.asking || !allowed} />
            )}
            <Button
              size="sm"
              disabled={!available || waiting || !!needsLogin}
              busy={test.isPending}
              onClick={check}
            >
              {failure && !reconnect && !needsLogin ? t("Retry check") : t("Check")}
            </Button>
            {browser && !device && !s.signed_in && (
              <Button
                size="sm"
                kind="primary"
                busy={signIn.isPending}
                disabled={!available}
                onClick={beginSignIn}
              >
                {waiting ? t("Restart sign-in") : t("Sign in")}
              </Button>
            )}
            {browser && s.signed_in && (
              <Button
                size="sm"
                disabled={pending}
                busy={out.isPending}
                onClick={() => out.mutate({ id: s.id })}
              >
                {t("Sign out")}
              </Button>
            )}
            <ServerPackage s={s} disabled={pending}>
              <Button
                size="sm"
                busy={remove.isPending}
                disabled={pending || !owner || !s.removal_review}
                onClick={async () => {
                  const review = s.removal_review;
                  if (!owner || !review) return;
                  const yes = await confirm({
                    title: t("Remove {name}?", { name: s.title }),
                    about: t("Agents lose its tools. You can add it again later."),
                    action: t("Remove"),
                    danger: true,
                  });
                  if (yes) remove.mutate({ id: s.id, review }, { onError: () => void refresh() });
                }}
              >
                {t("Remove")}
              </Button>
            </ServerPackage>
          </div>
          {localFailure && hasOutput && available && (
            <Output key={JSON.stringify([s.workspace_id, s.id, s.updated_at])} id={s.id} />
          )}
          {localFailure && available && s.transport.kind === "stdio" && !s.offered && !s.account_of && (
            <ProgramRepair
              key={JSON.stringify([s.updated_at, s.transport.command])}
              id={s.id}
              refresh={refresh}
            />
          )}
          {device && !s.signed_in && active && !s.asking && (
            <GitHubDevice server={s} disabled={pending} refresh={refresh} />
          )}
          {waiting && (
            <div className="flex flex-wrap items-center gap-2">
              <p className="w-full text-sm text-fg2">{t("Check the sign-in site before continuing.")}</p>
              <bdi dir="ltr" className="break-all font-medium">
                {signin.origin}
              </bdi>
              <Button
                size="sm"
                disabled={!available}
                onClick={() => {
                  handoff.open();
                  window.open(signin.href, "_blank", "noopener,noreferrer");
                }}
              >
                {t("Open sign-in")}
              </Button>
            </div>
          )}
          {signin === "invalid" && (
            <Note tone="trouble">{t("The server did not return a usable sign-in link.")}</Note>
          )}
          {signin === "expired" && (
            <Note tone="trouble">{t("The sign-in link expired. Sign in again.")}</Note>
          )}
          {signIn.error && !needsApp && <Note tone="trouble">{said(signIn.error.message)}</Note>}
        </div>
      )}
      {browser && !device && owner && active && !s.asking && !waiting && (needsApp || registering) && (
        <Registered
          s={s}
          intro={needsApp}
          onDone={() => {
            signIn.reset();
            setRegistering(false);
          }}
        />
      )}
      {browser && !device && owner && active && !s.asking && !waiting && !needsApp && !registering && (
        <div>
          <Button size="sm" kind="ghost" disabled={pending} onClick={() => setRegistering(true)}>
            {t("Use an app I registered")}
          </Button>
        </div>
      )}
      {http && !reviewAccess && (
        <ServerAccounts
          initial={addAccount}
          reconnect={reconnect}
          s={s}
          servers={servers}
          refresh={refresh}
          disabled={pending || waiting || !!s.asking || !allowed}
        />
      )}
      {!reviewAccess &&
        !s.offered &&
        !needsLogin &&
        active &&
        !s.asking &&
        checked &&
        !waiting &&
        !pending && <ServerLibrary id={s.id} />}
      {owner && !needsLogin && allowed && (
        <ToolSelection s={s} disabled={pending || waiting || !!s.asking || !allowed} refresh={refresh} />
      )}
      {s.offered && (s.not_offered?.length ?? 0) > 0 && allowed && (
        <p className="text-fg2">{t("The offer limits this workspace to the listed tools.")}</p>
      )}
      <Section title={t("Its tools")}>
        {needsLogin ? (
          <p className="text-fg2">
            {owner
              ? t("Sign in to see this account’s tools.")
              : t("Ask the owner to sign in to use this account’s tools.")}
          </p>
        ) : !checked && s.tools.length > 0 ? (
          <p className="text-fg2">
            {t("The previous tool list is unavailable until the server passes a check.")}
          </p>
        ) : s.tools.length === 0 ? (
          <Empty title={t("No tools yet")}>
            {active && !s.asking && owner && !waiting && !pending && !failure && emptyTools(s)}
          </Empty>
        ) : (
          <List>
            {s.tools.map((x) => (
              <Tool
                key={x.tool}
                s={s}
                x={x}
                owner={owner}
                disabled={!available || waiting || !!needsLogin}
                reviewAccess={reviewAccess}
              />
            ))}
          </List>
        )}
      </Section>
    </div>
  );
}

function Tool({
  s,
  x,
  owner,
  disabled,
  reviewAccess,
}: {
  s: McpServer;
  x: McpTool;
  owner: boolean;
  disabled: boolean;
  reviewAccess?: ReviewAccess;
}) {
  const set = useAction("mcp.classify");
  return (
    <Row
      title={x.name}
      stack
      sub={
        <>
          {x.description}
          {owner && !disabled && (
            <span className="block">
              {reviewAccess ? (
                reviewAccess(s, x)
              ) : (
                <ToolAccess key={x.access_id ?? x.tool} server={s} tool={x} />
              )}
            </span>
          )}
          {(!owner || !x.classified) && (
            <span className="block">
              {x.classified ? label(x.effect) : t("Counts as sending until you choose.")}
            </span>
          )}
        </>
      }
      meta={
        owner ? (
          <Select
            label={t("What {name} may do", { name: x.name })}
            value={x.classified ? x.effect : null}
            placeholder={t("Choose")}
            disabled={disabled || set.isPending}
            options={kinds.map((k) => ({ value: k, label: label(k) }))}
            onChange={(effect) => set.mutate({ id: s.id, tool: x.name, effect })}
          />
        ) : undefined
      }
    />
  );
}

/** An app the owner registered with the server by hand, when it will not let Chausar do so. */
function Registered({ s, intro, onDone }: { s: McpServer; intro: boolean; onDone: () => void }) {
  const [clientId, setClientId] = useState("");
  const [secret, setSecret] = useState("");
  const save = useAction("mcp.client_set", {
    onSuccess: () => {
      setSecret("");
      setClientId("");
      onDone();
    },
  });
  return (
    <Section title={t("An app registered by hand")}>
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate({ id: s.id, client_id: clientId.trim(), client_secret: secret || null });
        }}
      >
        <p className="text-fg2">
          {intro
            ? t(
                "This server does not let Chausar sign up by itself. Register an app with it and paste its id here.",
              )
            : t("Use this only when the server does not let Chausar sign up by itself.")}{" "}
          {s.own_client && t("An app is in use now. Leave the id empty to go back to signing up by itself.")}
        </p>
        <Field label={t("App id")}>
          <Input value={clientId} onChange={(e) => setClientId(e.target.value)} autoComplete="off" />
        </Field>
        <Field label={t("App secret")} optional hint={t("Kept in the vault and never shown again.")}>
          <Input
            type="password"
            value={secret}
            onChange={(e) => setSecret(e.target.value)}
            autoComplete="off"
          />
        </Field>
        <div>
          <Button
            kind="primary"
            type="submit"
            busy={save.isPending}
            disabled={!clientId.trim() && !s.own_client}
          >
            {t("Save")}
          </Button>
        </div>
      </form>
    </Section>
  );
}

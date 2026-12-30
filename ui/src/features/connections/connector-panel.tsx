import { BusinessNotesEntry } from "@/features/inbox/business-notes";
import { LinqFields, LinqLine } from "./linq";
import { PairPhone, WhatsAppChats } from "./whatsapp-device";
import { GmailSync } from "./gmail-sync";
import { MailFields } from "./mail-setup";
import { MailFolders } from "./mail-folders";
import { TeamsSync } from "./teams-sync";
import { useEffect, useRef, useState } from "react";
import type { ConnectorCard, Money, ConnectStep } from "@/contracts";
import { asError, useAction, useCall, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  Facts,
  Field,
  Input,
  List,
  Load,
  MoneyInput,
  money,
  Row,
  Section,
  StateLabel,
  Status,
  Time,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, closePanel } from "@/shell/panel";
import { available, requested } from "./required";
import { AppMark } from "./app-mark";
import { BrowserConnect } from "./browser-connect";
import { forConnector, accountPages, directKeyPages } from "./browser-route";
import { useOwner } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { GoogleSetup } from "./google-setup";
import { googleGrant, grantLabel, grantNote, isGoogle } from "./google-access";
import { Belongs } from "./belongs";
import { SecureKey, SettingsKey } from "./secure-key";
import { effectWords } from "./words";

/** One service: what it enables, what it costs, how to sign in, and what agents may do with it. */
export default function ConnectorPanel({ id }: PanelProps) {
  const ws = useWorkspace();
  const request = id.startsWith("required/") ? requested(id.slice("required/".length)) : null;
  const list = useOp("connectors.list", {}, { topics: ["connections"] });
  return (
    <Panel title={t("Connection")}>
      <Load query={list}>
        {(v) => {
          const c = v.connectors.find((x) => x.id === (request?.service ?? id));
          if (!c) return <p>{t("This connector no longer exists.")}</p>;
          const rows = request ? available(c, request.account) : c.connections;
          if (request?.account && !rows.length)
            return <p>{t("This account is unavailable. Review the task before changing accounts.")}</p>;
          return (
            <Card
              key={ws.id + ":" + id}
              c={{ ...c, connections: rows }}
              required={!!request}
              fixed={!!request?.account}
            />
          );
        }}
      </Load>
    </Panel>
  );
}

function Card({ c, required, fixed }: { c: ConnectorCard; required: boolean; fixed: boolean }) {
  const [signing, setSigning] = useState<ConnectStep | "start" | null>(null);
  const isOwner = useOwner();
  const me = useOp("people.me", {}, { enabled: c.id === "linq", topics: ["devices", "workspaces"] });
  const owner = isOwner && (c.id !== "linq" || (!me.error && me.data?.host_owner));
  const direct = useAction("connections.start");
  const [label, setLabel] = useState("");
  const recall = c.id === "recall";
  const duplicate =
    recall && c.connections.some((x) => x.label.trim().toLowerCase() === label.trim().toLowerCase());
  const device = c.id === "whatsapp_device";
  const personalBot = c.id === "linq" || c.id === "lark" || c.id === "sendblue";
  const route = forConnector(c.id);
  const page = accountPages[c.id];
  const pending = c.connections.some((x) => x.state === "signing_in");
  const ready = c.connections.some((x) => x.state === "ready" && x.account);
  const keyOnly = c.sign_in.length === 1 && c.sign_in[0] === "api_key";
  return (
    <div className="flex flex-col gap-6">
      <div>
        <div className="flex items-center gap-3">
          <AppMark id={c.id} />
          <h2 className="text-xl font-semibold">{c.name}</h2>
        </div>
        <p className="mt-3 text-fg2">{said(c.enables)}</p>
      </div>
      {required && (
        <div className="space-y-2 rounded-xl bg-wash p-3">
          <p className="font-medium">
            {ready
              ? t("Direct account connected")
              : fixed
                ? t("Reconnect the same account to continue.")
                : t("This task needs a direct connection.")}
          </p>
          {route && !ready && (
            <p className="text-sm text-fg2">
              {t("Signing in for chat alone won’t unlock this task. Use direct setup here.")}
            </p>
          )}
          <Button size="sm" onClick={closePanel}>
            {t("Back to task")}
          </Button>
        </div>
      )}
      {c.id === "linq" && !owner && !me.isLoading && (
        <p role="status">{t("Only the owner on this computer can manage or reply through Linq.")}</p>
      )}
      {owner && route && !required && <BrowserConnect route={route} />}
      {owner && c.id === "gmail" && !required && <GmailSync card={c} setup={() => setSigning("start")} />}
      {owner && (c.id === "outlook" || c.id === "mail") && !required && <MailFolders connector={c.id} />}
      {owner && c.id === "teams" && !required && <TeamsSync />}
      {owner && page && (
        <div className="flex flex-col items-start gap-2">
          <Button kind="primary" onClick={() => window.open(page, "_blank", "noopener,noreferrer")}>
            {t("Open {name}", { name: c.name })}
          </Button>
          <p className="text-sm text-fg2">
            {t(
              "Create a key there, then return here to enter it. Opening the page alone won’t connect your account.",
            )}
          </p>
        </div>
      )}
      {c.id === "mail" && !required && (
        <div className="flex flex-wrap gap-2">
          <Button onClick={() => openPanel("connector", "gmail")}>{t("Gmail")}</Button>
          <Button onClick={() => openPanel("connector", "outlook")}>{t("Outlook")}</Button>
        </div>
      )}
      {c.connections.length > 0 && (!(device || personalBot) || owner) && (
        <Section title={route ? t("Direct accounts") : t("Accounts")}>
          <List>
            {c.connections.map((x) => (
              <Account key={x.id} id={x.id} connector={c.id} priced={c.priced} resume={setSigning} />
            ))}
          </List>
        </Section>
      )}
      {owner &&
        c.needs_account &&
        !pending &&
        !fixed &&
        (c.id !== "gmail" || required || ready) &&
        (!required || !ready) && (
          <div>
            {recall && (
              <div className="mb-3">
                <Field
                  label={t("Recall.ai workspace name")}
                  hint={
                    duplicate
                      ? t("Choose a different account name.")
                      : t("This name appears when you approve meeting costs. Leave out keys and passwords.")
                  }
                >
                  <Input
                    value={label}
                    onChange={(e) => setLabel(e.target.value)}
                    disabled={direct.isPending}
                    autoComplete="off"
                    maxLength={80}
                    required
                  />
                </Field>
              </div>
            )}
            <Button
              disabled={recall && (!label.trim() || duplicate)}
              kind={required ? "primary" : route ? "ghost" : "plain"}
              onClick={() =>
                (route && !(required && keyOnly)) || c.id === "mail"
                  ? setSigning("start")
                  : direct.mutate(
                      { connector: c.id, ...(recall ? { label: label.trim() } : {}) },
                      {
                        onSuccess: (next) => {
                          if (recall) setLabel("");
                          setSigning(next);
                        },
                      },
                    )
              }
              busy={direct.isPending}
            >
              {device
                ? t("Link a device")
                : c.id === "teams" && !ready
                  ? t("Connect Microsoft Teams")
                  : c.id === "lark" && !ready
                    ? t("Connect Feishu / Lark")
                    : required
                      ? t("Set up a direct account")
                      : ready
                        ? t("Connect another account")
                        : route
                          ? t("Advanced setup for direct workflows")
                          : page || keyOnly
                            ? t("Enter a key")
                            : t("Other email provider")}
            </Button>
          </div>
        )}
      <details className="text-sm text-fg2">
        <summary className="cursor-pointer font-medium">{t("Cost and requirements")}</summary>
        <Facts
          rows={[
            [t("Cost"), said(c.cost)],
            [t("Account"), c.needs_account ? t("Needs your account") : t("No account needed")],
            [
              t("Checked"),
              c.verification === "documented"
                ? device
                  ? t("Against WAHA documentation")
                  : t("Against the official documentation")
                : c.verification === "untested"
                  ? t("Not tried yet")
                  : t("Not fully checked"),
            ],
            [
              t("Note"),
              device
                ? t("Checked with a local test bridge only.")
                : c.verification_note && t(c.verification_note),
            ],
          ]}
        />
      </details>
      {!device && c.id !== "linq" && (
        <Section title={t("What agents may do with it")}>
          {route && <p className="text-sm text-fg2">{t("These actions apply to direct accounts.")}</p>}
          <List>
            {c.verbs.map((v) => (
              <Row
                key={v.tool}
                title={t(v.title)}
                sub={effectWords(v.effect)}
                meta={<code className="text-xs text-mute">{v.tool}</code>}
              />
            ))}
          </List>
        </Section>
      )}
      {!route && !isGoogle(c.id) && c.setup.length > 0 && (
        <Section title={t("How to set it up")}>
          <ol className="list-decimal space-y-2 pl-5 text-fg2">
            {c.setup.map((s) => (
              <li key={s}>{t(s)}</li>
            ))}
          </ol>
        </Section>
      )}
      {c.scopes.length > 0 && (
        <Section title={t("Permissions it asks for")}>
          <Facts rows={c.scopes.map((s) => [s.scope, said(s.why)])} />
        </Section>
      )}
      {signing && (!(device || personalBot) || owner) && (
        <SignIn c={c} initial={signing === "start" ? null : signing} onClose={() => setSigning(null)} />
      )}
    </div>
  );
}

function Account({
  id,
  connector,
  priced,
  resume,
}: {
  id: string;
  connector: string;
  priced: boolean;
  resume: (next: ConnectStep) => void;
}) {
  const workspace = useWorkspace();
  const conn = useOp("connections.get", { id }, { topics: ["connections"] });
  const [setting, setSetting] = useState(false);
  const owner = useOwner();
  const test = useAction("connections.test");
  const repair = useAction("connections.repair");
  const remove = useAction("connections.remove");
  return (
    <>
      <Load query={conn} rows={1}>
        {(x) => {
          if (x.id !== id || x.workspace_id !== workspace.id || x.connector !== connector)
            return <p role="alert">{t("The account changed. Review it in Connections.")}</p>;
          const review = x.removal_review;
          // Google lets people untick a permission and still finish signing in. Nothing recorded
          // is left as it was; a list without the permission is not ready to use.
          const granted =
            isGoogle(x.connector) && x.scopes.length > 0 ? googleGrant(x.connector, x.scopes) : null;
          const short =
            isGoogle(x.connector) &&
            granted &&
            granted !== "full" &&
            (x.state === "ready" || x.state === "needs_attention")
              ? { note: grantNote(x.connector, granted), label: grantLabel(granted) }
              : null;
          return (
            <Row
              title={
                x.connector === "recall"
                  ? x.label
                  : (x.account?.email ?? x.account?.handle ?? x.account?.name ?? x.label)
              }
              sub={
                <>
                  {(x.problem && said(x.problem)) ||
                    (x.connector === "linq" && x.state === "ready" ? (
                      t(
                        "Setup checks the fields locally. Each reply checks the chat and both numbers with Linq before sending.",
                      )
                    ) : x.connector === "sendblue" && x.state === "ready" ? (
                      t(
                        "Setup checks the saved fields only. Sendblue checks the API credentials on the first send.",
                      )
                    ) : x.last_ok_at && !short ? (
                      <>
                        {t("Last worked")} <Time at={x.last_ok_at} />
                      </>
                    ) : null)}
                  {priced && x.state === "ready" && <Used id={id} />}
                  {short && <span className="block whitespace-normal text-pretty">{short.note}</span>}
                </>
              }
              meta={
                x.state === "signing_in" ? (
                  <Status tone="needs">{t("Setup incomplete")}</Status>
                ) : x.connector === "linq" && x.state === "ready" ? (
                  <Status tone="done">{t("Linq line saved")}</Status>
                ) : short && x.state === "ready" ? (
                  <Status tone="needs">{short.label}</Status>
                ) : (
                  <StateLabel state={x.state} />
                )
              }
            >
              {owner &&
                x.connector === "mail" &&
                test.data?.id === x.id &&
                test.data.updated_at === x.updated_at &&
                test.data.state === "ready" &&
                x.state === "ready" &&
                !x.problem && (
                  <p role="status" className="text-sm text-fg2">
                    {t("IMAP and SMTP sign-in worked. No email was sent.")}
                  </p>
                )}
              {x.state === "ready" &&
                x.connector !== "lark" &&
                x.connector !== "linq" &&
                x.connector !== "sendblue" && <Belongs x={x} />}
              {x.connector === "linq" && x.state === "ready" && <LinqLine connection={x} />}
              {x.connector === "lark" && x.state === "ready" && <LarkCallback id={x.id} />}
              {x.connector === "sendblue" && x.state === "ready" && <SendblueCallback id={x.id} />}
              {x.connector === "whatsapp_device" && x.state === "ready" && !x.orphaned && (
                <WhatsAppChats key={JSON.stringify([x.workspace_id, id, x.account?.id])} id={id} />
              )}
              <div className="-mt-1 flex flex-wrap gap-1.5 pb-2">
                {owner && ["slack", "discord", "telegram"].includes(x.connector) && (
                  <BusinessNotesEntry id={id} />
                )}
                {x.connector !== "linq" &&
                  x.connector !== "sendblue" &&
                  (x.state === "ready" || (x.state === "needs_attention" && x.account)) && (
                    <Button size="sm" busy={test.isPending} onClick={() => test.mutate({ id })}>
                      {owner && x.connector === "mail" ? t("Check IMAP and SMTP") : t("Check")}
                    </Button>
                  )}
                {(((x.connector === "linq" || x.connector === "sendblue") && x.state === "ready") ||
                  x.state === "signing_in" ||
                  Boolean(short) ||
                  (x.connector !== "whatsapp_device" &&
                    ["needs_attention", "expired"].includes(x.state))) && (
                  <Button
                    kind={x.state === "signing_in" ? "plain" : "primary"}
                    size="sm"
                    disabled={remove.isPending}
                    busy={repair.isPending}
                    onClick={() =>
                      repair.mutate(
                        { id },
                        {
                          onSuccess: (next) => {
                            resume(next);
                            if (next.step === "open_url")
                              window.open(next.url, "_blank", "noopener,noreferrer");
                          },
                        },
                      )
                    }
                  >
                    {x.state === "signing_in" ? t("Continue setup") : t("Sign in again")}
                  </Button>
                )}
                {priced && x.state === "ready" && (
                  <Button size="sm" onClick={() => setSetting(true)}>
                    {t("Allowance")}
                  </Button>
                )}
                {owner && review && (
                  <Button
                    size="sm"
                    disabled={repair.isPending}
                    busy={remove.isPending}
                    onClick={() => remove.mutate({ id, review }, { onError: () => void conn.refetch() })}
                  >
                    {x.state === "signing_in" && !x.account
                      ? t("Cancel setup")
                      : x.connector === "whatsapp_device"
                        ? t("Unlink")
                        : t("Disconnect")}
                  </Button>
                )}
              </div>
            </Row>
          );
        }}
      </Load>
      {setting && (
        <Dialog open onOpenChange={(o) => !o && setSetting(false)} title={t("Monthly allowance")}>
          <AllowanceForm id={id} onDone={() => setSetting(false)} />
        </Dialog>
      )}
    </>
  );
}

function SendblueCallback({ id }: { id: string }) {
  const server = useCurrentServer();
  const path = `/hooks/connect/sendblue/${id}`;
  const address = URL.canParse(server.url) ? new URL(server.url) : undefined;
  return (
    <Field
      label={t("Sendblue receive webhook")}
      hint={t(
        "Use your public HTTPS relay and the same webhook secret in Sendblue. Wait for the person to write first.",
      )}
    >
      <Input
        readOnly
        value={address?.protocol === "https:" ? address.origin + path : path}
        onFocus={(event) => event.currentTarget.select()}
      />
    </Field>
  );
}

function LarkCallback({ id }: { id: string }) {
  const server = useCurrentServer();
  const path = `/hooks/connect/lark/${id}`;
  const address = URL.canParse(server.url) ? new URL(path, server.url) : undefined;
  const https = address?.protocol === "https:" ? address.href : undefined;
  return (
    <Field
      label={t("Feishu or Lark callback")}
      hint={
        https
          ? t("Paste this URL into the app's event settings, then send the bot a direct text.")
          : t(
              "Add this path to your public HTTPS relay address, then paste the full URL into the app's event settings.",
            )
      }
    >
      <Input readOnly value={https ?? path} onFocus={(event) => event.currentTarget.select()} />
    </Field>
  );
}

/** What a paid service has spent inside its allowance, shown beside the account. */
function Used({ id }: { id: string }) {
  const a = useOp("connections.allowance", { id }, { topics: ["policies", "policy_uses", "receipts"] });
  if (!a.data) return null;
  const { used, monthly } = a.data;
  return (
    <span className="block">
      {used && monthly
        ? t("{used} of {monthly} used in the last 30 days", { used: money(used), monthly: money(monthly) })
        : t("No allowance: you are asked before each paid call")}
    </span>
  );
}

/** Set, change or remove how much a paid service may spend in 30 days without asking. */
function AllowanceForm({ id, onDone }: { id: string; onDone: () => void }) {
  const a = useOp("connections.allowance", { id }, { topics: ["policies", "policy_uses", "receipts"] });
  const save = useAction("connections.allowance_set", { onSuccess: onDone });
  const [amount, setAmount] = useState<Money | null>(null);
  return (
    <Load query={a} rows={2}>
      {(x) => {
        const currency = x.currency ?? x.monthly?.currency ?? "USD";
        return (
          <form
            className="flex flex-col gap-4"
            onSubmit={(e) => {
              e.preventDefault();
              if (amount) save.mutate({ id, monthly: amount });
            }}
          >
            <p className="text-fg2">
              {t(
                "This service charges for each call. Inside the allowance, agents use it without asking. Past it, or when a price is not known in advance, you are asked.",
              )}
            </p>
            <Field label={t("Most it may spend in any 30 days")}>
              <MoneyInput value={amount ?? x.monthly ?? null} onChange={setAmount} currency={currency} />
            </Field>
            <div className="flex gap-2">
              <Button
                kind="primary"
                type="submit"
                busy={save.isPending}
                disabled={!amount || amount.minor <= 0}
              >
                {t("Save")}
              </Button>
              {x.monthly && (
                <Button busy={save.isPending} onClick={() => save.mutate({ id, monthly: null })}>
                  {t("Remove allowance")}
                </Button>
              )}
              <Button kind="ghost" onClick={onDone}>
                {t("Not now")}
              </Button>
            </div>
          </form>
        );
      }}
    </Load>
  );
}

/** Guided sign-in: a form, a browser sign-in, or a code, until the account is ready. */
export function SignIn({
  c,
  initial,
  onClose,
}: {
  c: ConnectorCard;
  initial: ConnectStep | null;
  onClose: () => void;
}) {
  const call = useCall();
  const [shown, setStep] = useState<ConnectStep | null>(initial);
  const [problem, setProblem] = useState("");
  const [busy, pending] = useState(false);
  const active = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const page = directKeyPages[c.id];
  const google = isGoogle(c.id) && (!shown || shown.step === "form");
  // These calls carry credentials. Never put them in a mutation cache, replay
  // them on reconnect, or echo a provider's error response back as a toast.
  const submit = async (run: () => Promise<ConnectStep | null>) => {
    if (active.current) return;
    active.current = true;
    pending(true);
    setProblem("");
    try {
      const next = await run();
      if (!mounted.current || !next) return;
      setStep(next);
      if (next.step === "open_url") window.open(next.url, "_blank", "noopener,noreferrer");
    } catch (e) {
      if (!mounted.current) return;
      if (c.id === "whatsapp_device" || c.id === "lark" || c.id === "linq") {
        setProblem(said(asError(e).message));
        return;
      }
      if (c.id === "mail") {
        // Only show known local diagnostics. Never display raw authentication replies.
        const reason = asError(e).message;
        if (
          [
            "This IMAP login changed. Restore the original server and user name or connect a separate mailbox.",
            "The mail server refused the user name or password.",
            "Use a mail server port from 1 to 65535.",
            "That server name is not valid.",
            "The mail server does not offer encryption on that port, so the password was not sent.",
          ].includes(reason)
        ) {
          setProblem(said(reason));
          return;
        }
      }
      const code = typeof e === "string" ? e : asError(e).code;
      setProblem(
        code === "busy"
          ? t("End computer control or close the other key window first.")
          : code === "changed" || code === "conflict" || code === "local"
            ? t("The connection changed. Close this window and check the account before trying again.")
            : code === "invalid" || code === "auth_required" || code === "invalid_input"
              ? t("Check the sign-in details for this service and enter them again.")
              : t("Could not confirm the sign-in. Check the account in Connections before trying again."),
      );
    } finally {
      active.current = false;
      if (mounted.current) pending(false);
    }
  };
  const begin = () =>
    void submit(() =>
      call("connections.start", {
        connector: c.id,
        ...(c.id === "github" ? { method: "api_key" as const } : {}),
      }),
    );
  const send = (values: Record<string, string>) =>
    void submit(() =>
      shown?.step === "form"
        ? call("connections.finish", { connection_id: shown.connection_id, values })
        : call("connections.start", { connector: c.id, values }),
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !active.current && onClose()}
      title={t("Connect {name}", { name: c.name })}
    >
      {problem && (
        <p role="alert" className="mb-3 text-sm text-fail">
          {problem}
        </p>
      )}
      {google && <GoogleSetup c={c} busy={busy} submit={send} />}
      {!google && !shown && (
        <div className="flex flex-col gap-4">
          <p className="text-fg2">{said(c.enables)}</p>
          <ol className="list-decimal space-y-2 pl-5 text-sm text-fg2">
            {c.setup.map((s) => (
              <li key={s}>{t(s)}</li>
            ))}
          </ol>
          <Button kind="primary" busy={busy} onClick={begin}>
            {t("Start")}
          </Button>
        </div>
      )}
      {!google && shown?.step === "form" && (
        <form
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            if (active.current) return;
            const form = e.currentTarget;
            const data = new FormData(form);
            const values = Object.fromEntries(
              shown.fields.map((f) => [f.name, String(data.get(f.name) ?? "")]),
            );
            for (const input of form.querySelectorAll<HTMLInputElement>("input[type=password]"))
              input.value = "";
            send(values);
          }}
        >
          {c.id === "whatsapp_device" && (
            <p className="text-sm text-fg2">
              {t("Only link your own number. WAHA is unofficial and WhatsApp may restrict your account.")}{" "}
              {t(
                "Run WAHA with GOWS, an API key and local access only. WAHA can read and store chats you don’t import.",
              )}
            </p>
          )}
          {page && (
            <div className="flex flex-col items-start gap-2 rounded-lg bg-wash p-3">
              <Button type="button" onClick={() => window.open(page, "_blank", "noopener,noreferrer")}>
                {t("Open {name}", { name: c.name })}
              </Button>
              <p className="text-sm text-fg2">
                {t(
                  "Create a key there, then return here to enter it. Opening the page alone won’t connect your account.",
                )}
              </p>
            </div>
          )}
          {c.id === "mail" ? (
            <MailFields
              key={shown.connection_id}
              form={shown}
              busy={busy}
              repair={() => void submit(() => call("connections.repair", { id: shown.connection_id }))}
            />
          ) : c.id === "linq" ? (
            <LinqFields key={shown.connection_id} form={shown} busy={busy} />
          ) : (
            <>
              <SecureKey c={c} id={shown.connection_id} busy={busy} submit={submit} />
              {shown.fields.map((f) => (
                <Field key={f.name} label={t(f.label)} hint={f.help && t(f.help)} optional={!f.required}>
                  <Input
                    type={f.secret ? "password" : "text"}
                    autoComplete="off"
                    placeholder={f.default ?? undefined}
                    name={f.name}
                    required={f.required && !f.default}
                    disabled={busy}
                  />
                </Field>
              ))}
              <Button kind="primary" type="submit" busy={busy}>
                {c.id === "whatsapp_device" ? t("Show QR code") : t("Connect")}
              </Button>
              {shown.reuse && <SettingsKey c={c} form={shown} busy={busy} submit={submit} />}
            </>
          )}
        </form>
      )}
      {shown?.step === "qr" && (
        <PairPhone id={shown.connection_id} review={shown.removal_review} close={onClose} />
      )}
      {shown?.step === "open_url" && <Opened step={shown} onClose={onClose} />}
      {shown?.step === "device" && (
        <div className="flex flex-col gap-3">
          <p>{t("Open this address and enter the code.")}</p>
          <a className="text-link" href={shown.verification_uri} target="_blank" rel="noreferrer">
            {shown.verification_uri}
          </a>
          <p className="nums text-2xl font-medium tracking-widest">{shown.user_code}</p>
          <Waiting id={shown.connection_id} onDone={onClose} />
        </div>
      )}
      {shown?.step === "done" && (
        <div className="flex flex-col gap-4">
          {c.id === "linq" && shown.connection.state === "ready" ? (
            <Status tone="done">{t("Linq line saved")}</Status>
          ) : (
            <StateLabel state={shown.connection.state} />
          )}
          <p>
            {shown.connection.problem ??
              (c.id === "linq" && shown.connection.state === "ready"
                ? t(
                    "Setup checks the fields locally. Each reply checks the chat and both numbers with Linq before sending.",
                  )
                : c.id === "sendblue" && shown.connection.state === "ready"
                  ? t(
                      "Setup checks the saved fields only. Sendblue checks the API credentials on the first send.",
                    )
                  : shown.connection.state !== "ready"
                    ? t("Sign-in did not finish.")
                    : t("Connected as {who}.", {
                        who:
                          shown.connection.account?.email ??
                          shown.connection.account?.name ??
                          shown.connection.label,
                      }))}
          </p>
          {c.id === "sendblue" && shown.connection.state === "ready" && (
            <SendblueCallback id={shown.connection_id} />
          )}
          {c.id === "linq" && shown.connection.state === "ready" && (
            <LinqLine connection={shown.connection} />
          )}
          {c.id === "lark" && shown.connection.state === "ready" && <LarkCallback id={shown.connection_id} />}
          {shown.ask_allowance && shown.connection.state === "ready" ? (
            <AllowanceForm id={shown.connection_id} onDone={onClose} />
          ) : (
            <Button kind="primary" onClick={onClose}>
              {t("Done")}
            </Button>
          )}
        </div>
      )}
    </Dialog>
  );
}

function Opened({
  step,
  onClose,
}: {
  onClose: () => void;
  step: Extract<ConnectStep, { step: "open_url" }>;
}) {
  return (
    <div className="flex flex-col gap-3">
      <p>{t("Sign in in the browser window. This page updates when you are done.")}</p>
      <Button kind="primary" onClick={() => window.open(step.url, "_blank", "noopener")}>
        {t("Open sign-in")}
      </Button>
      <Waiting id={step.connection_id} onDone={onClose} />
    </div>
  );
}

function Waiting({ id, onDone }: { id: string; onDone?: () => void }) {
  const conn = useOp("connections.get", { id }, { every: 2000 });
  const state = conn.data?.state;
  if (state === "ready")
    return (
      <div className="flex items-center gap-3">
        <Status tone="done">{t("Connected")}</Status>
        {onDone && <Button onClick={onDone}>{t("Done")}</Button>}
      </div>
    );
  if (state === "needs_attention")
    return <Status tone="trouble">{conn.data?.problem ?? t("Sign-in did not finish.")}</Status>;
  return <Status tone="working">{t("Waiting for sign-in")}</Status>;
}

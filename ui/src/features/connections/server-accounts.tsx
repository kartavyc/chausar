import { Plus } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { McpServer } from "@/contracts";
import { asError, type EngineError, useCall, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Section, Select } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";

export function tokenAccount(s: McpServer) {
  return (
    (!!s.account_of || s.origin === "import:plugin" || s.origin.startsWith("market:mcp/")) &&
    s.transport.kind === "http" &&
    Object.keys(s.transport.headers ?? {}).length > 0
  );
}

export function ServerAccounts({
  s,
  initial,
  reconnect,
  servers,
  refresh,
  disabled,
}: {
  s: McpServer;
  initial: boolean;
  reconnect: boolean;
  servers: McpServer[];
  refresh: () => Promise<unknown>;
  disabled: boolean;
}) {
  const owner = useOwner();
  const canAdd = useHas("mcp.add_account");
  const [adding, setAdding] = useState(initial);
  const group = s.account_of ?? s.id;
  const related = reconnect
    ? []
    : servers.filter((x) => x.id !== s.id && (x.id === group || x.account_of === group));
  const add = owner && canAdd && !s.account_of && !reconnect;
  if (!add && !related.length && !s.account_of) return null;
  return (
    <Section title={t("Accounts")}>
      <div className="space-y-3">
        {s.account_of && (
          <>
            <p className="text-fg2">
              {t(
                "You choose the label. It does not verify who signed in or select a mailbox within a service.",
              )}
            </p>
            <p className="text-fg2">
              {tokenAccount(s)
                ? t(
                    "To replace the token, remove this account, add it again and select its tools again in your workflows.",
                  )
                : t("After signing out and back in, select this account’s tools again in your workflows.")}
            </p>
          </>
        )}
        {related.length > 0 && (
          <div className="flex flex-wrap gap-2">
            {related.map((x) => (
              <Button key={x.id} size="sm" onClick={() => openPanel("mcp", x.id)}>
                {x.title}
              </Button>
            ))}
          </div>
        )}
        {add &&
          (adding ? (
            <NewAccount s={s} onCancel={() => setAdding(false)} refresh={refresh} disabled={disabled} />
          ) : (
            <Button size="sm" icon={Plus} disabled={disabled} onClick={() => setAdding(true)}>
              {t("Add another account")}
            </Button>
          ))}
      </div>
    </Section>
  );
}

function NewAccount({
  s,
  onCancel,
  refresh,
  disabled,
}: {
  s: McpServer;
  onCancel: () => void;
  refresh: () => Promise<unknown>;
  disabled: boolean;
}) {
  const [label, setLabel] = useState("");
  const [method, setMethod] = useState<"browser" | "token">("browser");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<EngineError>();
  const controller = useRef<AbortController | null>(null);
  useEffect(() => () => controller.current?.abort(), []);
  const call = useCall();
  return (
    <form
      className="space-y-3 rounded-md border border-line p-3"
      onSubmit={async (e) => {
        e.preventDefault();
        if (controller.current || disabled || !label.trim()) return;
        const request = new AbortController();
        controller.current = request;
        setPending(true);
        setError(undefined);
        try {
          // Read a token only on submit. It never goes into React state or the query cache.
          const form = e.currentTarget;
          const token = method === "token" ? String(new FormData(form).get("token") ?? "").trim() : null;
          const account = await call(
            "mcp.add_account",
            { id: s.id, label: label.trim(), token },
            request.signal,
          );
          form.reset();
          await refresh();
          if (!request.signal.aborted) openPanel("mcp", account.id);
        } catch (e) {
          if (!request.signal.aborted) setError(asError(e));
        } finally {
          if (!request.signal.aborted) {
            controller.current = null;
            setPending(false);
          }
        }
      }}
    >
      <p className="text-fg2">
        {t("Only the server address is reused. Each account has its own sign-in and permissions.")}
      </p>
      <Field
        label={t("Account label")}
        hint={t("This label appears in workflows and receipts. It does not verify who signed in.")}
      >
        <Input
          autoComplete="off"
          value={label}
          onChange={(e) => setLabel(e.target.value)}
          disabled={pending}
          maxLength={64}
          placeholder={t("For example, Client projects")}
        />
      </Field>
      <Field label={t("Sign in with")}>
        <Select<"browser" | "token">
          value={method}
          onChange={setMethod}
          disabled={pending}
          options={[
            { value: "browser", label: t("Browser sign-in") },
            { value: "token", label: t("Bearer token") },
          ]}
        />
      </Field>
      {method === "token" ? (
        <Field label={t("Bearer token")} hint={t("Kept in the vault and never shown again.")}>
          <Input name="token" type="password" required autoComplete="off" disabled={pending} />
        </Field>
      ) : (
        <p className="text-fg2">
          {t("On the next screen, choose Sign in and confirm the right account in your browser.")}
        </p>
      )}
      {error && <ErrorNote error={error} />}
      <div className="flex gap-2">
        <Button type="submit" size="sm" kind="primary" busy={pending} disabled={!label.trim() || disabled}>
          {t("Save account")}
        </Button>
        <Button type="button" size="sm" kind="ghost" disabled={pending} onClick={onCancel}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}

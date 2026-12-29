import { useLayoutEffect, useRef, useState } from "react";
import { useCall, useWorkspace } from "@/engine";
import type { PluginPlan } from "@/features/connections/plugin-file";
import { sameAddress } from "@/features/connections/plugin-folder";
import { t } from "@/i18n";
import { useSetupPolicy } from "./app-setup-policy";
import { Button, Field, Input, Segmented } from "@/kit";
import { webAccounts } from "./app-catalog";

export function privateHeaders(plan: PluginPlan, values: string[]) {
  const headers: Record<string, string> = {};
  for (const [i, field] of plan.fields.entries()) {
    const raw = values[i] ?? "";
    const value = field.bearer ? raw.trim().replace(/^Bearer(?:\s+|$)/i, "") : raw.trim();
    if (!value || /[^\x20-\x7e]/.test(raw) || /\s/.test(value)) return { invalid: i };
    headers[field.header] = field.bearer ? "Bearer " + value : value;
  }
  return { headers };
}

type WebSetupProps = {
  name: string;
  plan: PluginPlan;
  choose: (id: string) => void;
  refresh: () => void;
  refreshing: boolean;
};

export function AppWebSetup(props: WebSetupProps) {
  const policy = useSetupPolicy();
  return policy.notice ?? <WebForm {...props} refreshing={props.refreshing || policy.refreshing} />;
}

function WebForm({ name, plan, choose, refresh, refreshing }: WebSetupProps) {
  const workspace = useWorkspace().id;
  const call = useCall();
  const [key, setKey] = useState(!plan.login && !!plan.fields.length);
  const [invalid, setInvalid] = useState<number>();
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const inputs = useRef<(HTMLInputElement | null)[]>([]);
  const live = useRef(false);
  const saving = useRef(false);
  useLayoutEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  async function save() {
    if (saving.current || refreshing) return;
    // Never put access keys in mutation caches, URLs or retried requests.
    const fields = key
      ? privateHeaders(
          plan,
          inputs.current.map((el) => el?.value ?? ""),
        )
      : { headers: {} };
    if (fields.invalid !== undefined) {
      setInvalid(fields.invalid);
      inputs.current[fields.invalid]?.focus();
      return;
    }
    for (const input of inputs.current) if (input) input.value = "";
    saving.current = true;
    setBusy(true);
    setFailed(false);
    setInvalid(undefined);
    try {
      const current = webAccounts(await call("mcp.list", {}), workspace);
      if (!live.current || current.some((s) => sameAddress(s.transport.url, plan.url))) return;
      const saved = await call("mcp.add", {
        name,
        origin: "import:plugin",
        transport: { kind: "http", url: plan.url, headers: fields.headers },
      });
      if (live.current) choose(saved.id);
    } catch {
      if (live.current) setFailed(true);
    } finally {
      saving.current = false;
      if (live.current) {
        setBusy(false);
        refresh();
      }
    }
  }

  return (
    <div className="space-y-3">
      {plan.login && !!plan.fields.length && (
        <Segmented<"web" | "key">
          label={t("How you’ll connect")}
          value={key ? "key" : "web"}
          onChange={(v) => {
            setKey(v === "key");
            setInvalid(undefined);
          }}
          options={[
            { value: "web", label: t("Browser sign-in"), disabled: busy },
            { value: "key", label: t("Access key"), disabled: busy },
          ]}
        />
      )}
      {key ? (
        <>
          <p>{t("Enter a key issued by this provider only. Chausar keeps private values in the vault.")}</p>
          {plan.fields.map(({ header, bearer }, i) => (
            <Field key={header} label={bearer ? t("Bearer token") : header}>
              <Input
                type="password"
                ref={(el) => {
                  inputs.current[i] = el;
                }}
                autoComplete="new-password"
                disabled={busy}
                spellCheck={false}
                aria-invalid={invalid === i}
              />
            </Field>
          ))}
          {invalid !== undefined && (
            <p role="alert">{t("Enter each private value without spaces or line breaks.")}</p>
          )}
        </>
      ) : (
        <p>
          {plan.login
            ? t("After adding, sign in through your browser and check the tools.")
            : t("Adding only saves the address. Check the tools next to see what is available.")}
        </p>
      )}
      <Button kind="primary" busy={busy} disabled={refreshing} onClick={() => void save()}>
        {t("Add to workspace")}
      </Button>
      {failed && (
        <p role="alert">{t("Could not confirm the addition. Check Connections before trying again.")}</p>
      )}
    </div>
  );
}

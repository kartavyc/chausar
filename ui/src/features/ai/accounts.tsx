import { useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useRef, useState } from "react";
import type { AccountService, Provider } from "@/contracts";
import { asError, type EngineError, useCall, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Select, ErrorNote, toast } from "@/kit";
import { useBusinessName } from "./where";
import { works } from "./ask";
import { isCodexAccount } from "./plan-credits";

// Older servers know providers.add but accept neither named accounts nor a manual model.
function useAccountFields() {
  const spec = useOperations().data?.get("providers.add")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  return spec?.properties;
}

export function useAccountSetup() {
  const fields = useAccountFields();
  return !!fields?.service && !!fields.manual_model;
}

const services: Record<AccountService, string> = {
  openai: "OpenAI",
  anthropic: "Anthropic",
  gemini: "Google Gemini",
  openrouter: "OpenRouter",
  deepseek: "DeepSeek",
  inception: "Inception",
};

export function ScopeNote() {
  const name = useBusinessName();
  return (
    <p className="rounded-lg border border-line p-3 text-sm text-fg2">
      {t(
        "Only {name} can use this connection at first. Teammates and agents there can use it too. One short test may cost money.",
        { name },
      )}
    </p>
  );
}

export function ManualModel({
  value,
  onChange,
  disabled,
}: {
  value: string;
  onChange: (id: string) => void;
  disabled?: boolean;
}) {
  return (
    <Field
      label={t("Model ID")}
      optional
      hint={t("Leave blank to discover models. If the server has no list, enter the exact name it accepts.")}
    >
      <Input
        autoComplete="off"
        spellCheck={false}
        value={value}
        disabled={disabled}
        maxLength={256}
        onChange={(e) => onChange(e.target.value)}
      />
    </Field>
  );
}

export function AddAccount({
  close,
  onAdded,
  list = [],
}: {
  close: () => void;
  onAdded?: (id: string) => void;
  list?: Provider[];
}) {
  const supported = !!useAccountFields()?.codex_account;
  const [service, setService] = useState<AccountService | "codex">("openai");
  const codex = service === "codex";
  const key = useRef<HTMLInputElement>(null);
  const [entered, setEntered] = useState(false);
  const clear = () => {
    if (key.current) key.current.value = "";
    setEntered(false);
  };
  const [name, setName] = useState("");
  const call = useCall();
  const client = useQueryClient();
  const [pending, setPending] = useState(false);
  const [error, failed] = useState<EngineError>();
  // Offer a way back to an unfinished sign-in, never overwrite it or
  // mistake a similarly named key or custom program for a Codex login.
  const existing =
    !pending &&
    codex &&
    onAdded &&
    list.find(
      (p) => p.custom && isCodexAccount(p) && p.name.toLowerCase() === `Codex · ${name.trim()}`.toLowerCase(),
    );
  const short = !name.trim() || (codex ? !supported : !entered);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const value = key.current?.value.trim();
    if ((!codex && !value) || short || pending || existing) return;
    // Keep credentials out of mutation history and out of failed forms.
    clear();
    setPending(true);
    failed(undefined);
    try {
      const input =
        service === "codex"
          ? { name: name.trim(), codex_account: true }
          : { name: name.trim(), service, key: value };
      const p = await call("providers.add", input);
      void client.invalidateQueries({ queryKey: ["providers.list"] });
      onAdded?.(p.id);
      if (codex) {
        toast(t("Choose Sign in beside {name}.", { name: p.name }));
      } else
        toast(works(p) ? t("{name} answered", { name: p.name }) : t("Check the connection before using it."));
      close();
    } catch (e) {
      const problem = asError(e);
      if (problem.get("need") === "different_name")
        void client.invalidateQueries({ queryKey: ["providers.list"] });
      failed(problem);
    } finally {
      setPending(false);
    }
  };
  return (
    <Dialog
      open
      title={t("Add account")}
      about={
        codex
          ? t(
              "Add a separate sign-in for your own personal ChatGPT account. Other Codex sign-ins stay as they are.",
            )
          : t(
              "Use another API key without replacing an existing account. Choose it for an agent or a chat by its label.",
            )
      }
      width="sm"
      onOpenChange={(o) => !o && !pending && close()}
      actions={
        <>
          <Button disabled={pending} onClick={close}>
            {t("Cancel")}
          </Button>
          {existing ? (
            <Button
              kind="primary"
              onClick={() => {
                onAdded?.(existing.id);
                close();
              }}
            >
              {t("Show existing account")}
            </Button>
          ) : (
            <Button
              kind="primary"
              form="named-account"
              type="submit"
              busy={pending}
              why={short && (codex ? t("Enter an account label") : t("Enter the label and key"))}
            >
              {codex ? t("Add account") : t("Add and test")}
            </Button>
          )}
        </>
      }
    >
      <form id="named-account" className="flex flex-col gap-4" onSubmit={submit}>
        <Field label={t("AI service")}>
          <Select
            value={service}
            options={[
              ...Object.entries(services)
                .filter(
                  ([value]) =>
                    (value !== "deepseek" && value !== "inception") || list?.some((p) => p.id === value),
                )
                .map(([value, label]) => ({ value, label })),
              ...(supported ? [{ value: "codex", label: t("Codex with ChatGPT") }] : []),
            ]}
            disabled={pending}
            onChange={(v) => {
              if (v !== service) {
                setService(v as typeof service);
                clear();
                failed(undefined);
              }
            }}
          />
        </Field>
        <Field
          label={t("Account label")}
          hint={
            codex
              ? t("Choose a label teammates can see. Leave out private details.")
              : t("Your label is visible to teammates. It does not verify who owns the key.")
          }
        >
          <Input
            value={name}
            autoFocus
            maxLength={60}
            disabled={pending}
            onChange={(e) => {
              setName(e.target.value);
              failed(undefined);
            }}
          />
        </Field>
        {existing ? (
          <div role="status" className="space-y-1 text-sm wrap-anywhere">
            <p className="font-medium">{existing.name}</p>
            <p className="text-fg2">
              {existing.state === "needs_sign_in"
                ? t(
                    "This label is saved. Sign in beside it to finish, or use a different label for a new account.",
                  )
                : t("This label is already in use. Choose a different label to add another account.")}
            </p>
          </div>
        ) : codex ? (
          <p className="rounded-lg border border-line p-3 text-sm text-fg2">
            {t(
              "Next, sign in beside the new label. One short test may use your plan. Check the account shown before allowing a workspace to use it.",
            )}
          </p>
        ) : (
          <>
            <Field label={t("Key")} hint={t("Kept encrypted where Chausar runs, and never shown again.")}>
              <Input
                type="password"
                disabled={pending}
                autoComplete="off"
                spellCheck={false}
                ref={key}
                onChange={(e) => setEntered(!!e.target.value.trim())}
              />
            </Field>
            <ScopeNote />
          </>
        )}
        {!existing && error && <ErrorNote error={error} />}
      </form>
    </Dialog>
  );
}

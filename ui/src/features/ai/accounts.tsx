import { useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useRef, useState } from "react";
import type { AccountService } from "@/contracts";
import { asError, type EngineError, useCall, useOperations, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Select, ErrorNote, toast } from "@/kit";
import { works } from "./ask";

// Older servers know providers.add but accept neither named accounts nor a manual model.
export function useAccountSetup() {
  const spec = useOperations().data?.get("providers.add")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  return !!spec?.properties?.service && !!spec.properties.manual_model;
}

const services: Record<AccountService, string> = {
  openai: "OpenAI",
  anthropic: "Anthropic",
  gemini: "Google Gemini",
  openrouter: "OpenRouter",
};

export function ScopeNote() {
  const ws = useWorkspace();
  return (
    <p className="rounded-lg border border-line p-3 text-sm text-fg2">
      {t(
        "Only {name} can use this connection at first. Teammates and agents there can use it too. One short test may cost money.",
        { name: ws.name },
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

export function AddAccount({ close }: { close: () => void }) {
  const [service, setService] = useState<AccountService>("openai");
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
  const short = !name.trim() || !entered;
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const value = key.current?.value.trim();
    if (!value || short || pending) return;
    // Keep credentials out of mutation history and out of failed forms.
    clear();
    setPending(true);
    failed(undefined);
    try {
      const p = await call("providers.add", { name: name.trim(), service, key: value });
      void client.invalidateQueries({ queryKey: ["providers.list"] });
      toast(works(p) ? t("{name} answered", { name: p.name }) : t("Check the connection before using it."));
      close();
    } catch (e) {
      failed(asError(e));
    } finally {
      setPending(false);
    }
  };
  return (
    <Dialog
      open
      title={t("Add account")}
      about={t(
        "Use another API key without replacing an existing account. Choose it for an agent or a chat by its label.",
      )}
      width="sm"
      onOpenChange={(o) => !o && !pending && close()}
      actions={
        <>
          <Button disabled={pending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            form="named-account"
            type="submit"
            busy={pending}
            why={short && t("Enter the label and key")}
          >
            {t("Add and test")}
          </Button>
        </>
      }
    >
      <form id="named-account" className="flex flex-col gap-4" onSubmit={submit}>
        <Field label={t("AI service")}>
          <Select
            value={service}
            options={Object.entries(services).map(([value, label]) => ({ value, label }))}
            disabled={pending}
            onChange={(v) => {
              if (v !== service) {
                setService(v as AccountService);
                clear();
                failed(undefined);
              }
            }}
          />
        </Field>
        <Field
          label={t("Account label")}
          hint={t("Your label is visible to teammates. It does not verify who owns the key.")}
        >
          <Input
            value={name}
            autoFocus
            maxLength={60}
            disabled={pending}
            onChange={(e) => setName(e.target.value)}
          />
        </Field>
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
        {error && <ErrorNote error={error} />}
      </form>
    </Dialog>
  );
}

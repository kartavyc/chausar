import { useState } from "react";
import type { AccountService } from "@/contracts";
import { useAction, useOperations, useWorkspace } from "@/engine";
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
  const [key, setKey] = useState("");
  const [name, setName] = useState("");
  const add = useAction("providers.add", {
    quiet: true,
    onSuccess: (p) => {
      toast(works(p) ? t("{name} answered", { name: p.name }) : t("Check the connection before using it."));
      close();
    },
  });
  const short = !name.trim() || !key.trim();
  return (
    <Dialog
      open
      title={t("Add account")}
      about={t(
        "Use another API key without replacing an existing account. Choose it for an agent or a chat by its label.",
      )}
      width="sm"
      onOpenChange={(o) => !o && !add.isPending && close()}
      actions={
        <>
          <Button disabled={add.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            form="named-account"
            type="submit"
            busy={add.isPending}
            why={short && t("Enter the label and key")}
          >
            {t("Add and test")}
          </Button>
        </>
      }
    >
      <form
        id="named-account"
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (short || add.isPending) return;
          add.mutate({ name: name.trim(), service, key: key.trim() });
        }}
      >
        <Field label={t("AI service")}>
          <Select
            value={service}
            options={Object.entries(services).map(([value, label]) => ({ value, label }))}
            disabled={add.isPending}
            onChange={(v) => {
              if (v !== service) {
                setService(v as AccountService);
                setKey("");
                add.reset();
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
            disabled={add.isPending}
            onChange={(e) => setName(e.target.value)}
          />
        </Field>
        <Field label={t("Key")} hint={t("Kept encrypted where Chausar runs, and never shown again.")}>
          <Input
            type="password"
            disabled={add.isPending}
            autoComplete="off"
            spellCheck={false}
            value={key}
            onChange={(e) => setKey(e.target.value)}
          />
        </Field>
        <ScopeNote />
        {add.error && <ErrorNote error={add.error} />}
      </form>
    </Dialog>
  );
}

import { useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useRef, useState } from "react";
import { type EngineError, type Provider, asError } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Field, Input, Segmented, toast } from "@/kit";
import { connectionAgreement, useAccessAttempt } from "./access-review";
import { ManualModel, ScopeNote, useAccountSetup } from "./accounts";
import { works } from "./ask";
import type { LocalServerAddress } from "./local-server-discovery";
import { useMayConnectAI } from "./where";

export function AddOwn({ onClose, initial }: { onClose: () => void; initial?: LocalServerAddress }) {
  const setup = useAccountSetup();
  const [model, setModel] = useState("");
  const [kind, setKind] = useState<"server" | "program">("server");
  const [name, setName] = useState(() => (initial ? t("{name} server", { name: initial.name }) : ""));
  const [where, setWhere] = useState(initial?.base_url ?? "");
  const keyField = useRef<HTMLInputElement>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const clearKey = () => {
    if (keyField.current) keyField.current.value = "";
  };
  const [error, setError] = useState<EngineError>();
  const {
    call,
    run,
    pending: busy,
    dialog,
  } = useAccessAttempt(JSON.stringify([kind, name, where, model]), useMayConnectAI());
  const client = useQueryClient();
  // It stays in the list either way. Only one that replied is said to work.
  const saved = (p: Provider) => {
    if (works(p)) toast(t("{name} answered", { name: p.name }));
    onClose();
  };
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const label = name.trim();
    const location = where.trim();
    if (busy || !label || !location) return;
    const key = keyField.current?.value.trim() || undefined;
    clearKey();
    setError(undefined);
    try {
      const p = await run(async ({ signal, review, submit }) => {
        // Submit directly so a key stays out of React Query mutation history.
        if (kind === "server") {
          const input = {
            name: label,
            base_url: location,
            key,
            manual_model: (setup && model.trim()) || undefined,
          };
          return submit(() => call("providers.add", input));
        }
        const [command, ...args] = location.split(/\s+/);
        const input = { name: label, command, args };
        try {
          // The engine can reject this with a disclosure before registering or starting the program.
          return await call("providers.add", input, signal);
        } catch (e) {
          const error = asError(e);
          if (error.get("need") !== "agreement") throw error;
          const warning = error.get("before_connect") ?? error.message;
          if (!(await review({ name: label, warning, action: "connect", opener: addButton }))) return;
          return submit(() => call("providers.add", { ...input, ...connectionAgreement(warning) }));
        }
      });
      if (p) {
        void client.invalidateQueries({ queryKey: ["providers.list"] });
        saved(p);
      }
    } catch (e) {
      setError(asError(e));
    }
  };
  return (
    <>
      <Dialog
        open
        onOpenChange={(o) => !o && !busy && onClose()}
        title={t("Add your own AI")}
        width="sm"
        actions={
          <>
            <Button disabled={busy} onClick={onClose}>
              {t("Cancel")}
            </Button>
            <Button
              ref={addButton}
              kind="primary"
              type="submit"
              form="own"
              busy={busy}
              why={(!name.trim() || !where.trim()) && t("Fill in both first")}
            >
              {t("Add and test")}
            </Button>
          </>
        }
      >
        <form id="own" onSubmit={submit} className="flex flex-col gap-4">
          <Segmented
            className="self-start"
            label={t("Kind")}
            value={kind}
            onChange={(v) => {
              if (v !== kind && !busy) {
                clearKey();
                setKind(v);
                setWhere("");
                setModel("");
                setError(undefined);
              }
            }}
            options={[
              { value: "server", label: t("A server") },
              { value: "program", label: t("A program") },
            ]}
          />
          <Field label={t("Name")}>
            <Input
              autoFocus
              value={name}
              disabled={busy}
              maxLength={60}
              onChange={(e) => setName(e.target.value)}
            />
          </Field>
          <Field
            label={kind === "server" ? t("Address") : t("Command")}
            hint={
              kind === "server"
                ? t("It must speak OpenAI’s Chat Completions.")
                : t("It must speak the Agent Client Protocol.")
            }
            error={error && `${said(error.message)} ${said(error.recovery ?? "")}`}
          >
            <Input
              value={where}
              spellCheck={false}
              disabled={busy}
              placeholder={kind === "server" ? "https://example.com/v1" : "my-agent --acp"}
              onChange={(e) => {
                setWhere(e.target.value);
                setModel("");
                clearKey();
                setError(undefined);
              }}
            />
          </Field>
          {kind === "server" && setup && <ManualModel value={model} onChange={setModel} disabled={busy} />}
          {kind === "server" && (
            <Field label={t("Key")} optional>
              <Input type="password" autoComplete="off" spellCheck={false} ref={keyField} disabled={busy} />
            </Field>
          )}
          {kind === "server" && setup && <ScopeNote />}
        </form>
      </Dialog>
      {dialog}
    </>
  );
}

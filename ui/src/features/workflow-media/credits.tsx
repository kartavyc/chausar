import { createContext, use, useEffect, useState } from "react";
import type { Approval, GenerateInput, Money } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input } from "@/kit";
import { useOwner } from "@/shell/role";
import { later } from "./request";

type Request = {
  input: unknown;
  service: string;
  model: string;
  basis: string;
  amount?: Money | null;
};

// A note is a comparison for one matching request, never an input to the order,
// a provider quote or a permission. Do not put prompts or file IDs in settings.
export function creditRequest({ input, service, model, basis, amount }: Request) {
  const i = input as GenerateInput | undefined;
  if (typeof i?.prompt !== "string" || !i.prompt.trim() || !service || !model || !basis) return;
  const refs = i.refs ?? [];
  if (!Array.isArray(refs) || refs.some((ref) => typeof ref !== "string" || later(ref))) return;
  const parts = [i.kind, i.prompt, i.count ?? 1, i.seconds, i.aspect, i.voice];
  if (parts.some(later)) return;
  return JSON.stringify([service, model, basis, amount?.currency, amount?.minor, ...parts, refs]);
}

export async function creditKey(workspace: string, order: string) {
  const bytes = new TextEncoder().encode(JSON.stringify([workspace, order]));
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  return (
    "content.credit-estimate." +
    Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join("")
  );
}

// Keep the customer's decimal as written. No exchange rate or rounding.
export function creditValue(value: unknown): value is string {
  return typeof value === "string" && /^(?:0|[1-9]\d{0,8})(?:\.\d{1,6})?$/.test(value) && /[1-9]/.test(value);
}

export function ApprovalCredits({ approval }: { approval: Approval }) {
  const row = (label: string) =>
    approval.facts.shown?.find((s) => !s.written && s.label === label)?.text ?? "";
  return (
    <Credits
      input={approval.input}
      service={row("Made by")}
      model={row("Model")}
      basis={row("How it is priced")}
      amount={approval.facts.amount}
    />
  );
}

// A workflow review reads each note once for both its row and its subtotal.
export const ReviewNotes = createContext<ReadonlyMap<string, unknown> | null>(null);

export function Credits(props: Request & { editable?: boolean }) {
  const order = creditRequest(props);
  const notes = use(ReviewNotes);
  if (notes && !props.editable) return <CreditLine value={order && notes.get(order)} />;
  return order ? <Lookup key={order} order={order} editable={props.editable} /> : <Unknown />;
}

function CreditLine({ value }: { value: unknown }) {
  if (!creditValue(value)) return <Unknown />;
  return (
    <p className="nums">
      {value === "1"
        ? t("Your estimate · 1 provider credit per order")
        : t("Your estimate · {credits} provider credits per order", { credits: value })}
    </p>
  );
}

function Unknown() {
  return <p className="text-sm text-fg2">{t("Provider credits unknown")}</p>;
}

function Lookup({ order, editable }: { order: string; editable?: boolean }) {
  const workspace = useWorkspace().id;
  const owner = useOwner();
  const available = useHasAll(["settings.get", "settings.set"]);
  const [lookup, setLookup] = useState<{ workspace: string; key: string }>();
  useEffect(() => {
    if (!owner || !available) return;
    // Do not make a settings request on every keystroke in the step editor.
    let cancelled = false;
    const timer = setTimeout(
      () => {
        void creditKey(workspace, order)
          .then((key) => {
            if (!cancelled) setLookup({ workspace, key });
          })
          .catch(() => {
            /* Without a secure context, leave credits unknown. */
          });
      },
      editable ? 250 : 0,
    );
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [workspace, order, owner, available, editable]);
  if (!owner || !available || lookup?.workspace !== workspace) return <Unknown />;
  return <Note key={lookup.key} setting={lookup.key} editable={editable} />;
}

function Note({ setting, editable }: { setting: string; editable?: boolean }) {
  const note = useOp("settings.get", { key: setting });
  const [draft, setDraft] = useState<string>();
  const save = useAction("settings.set", {
    onSuccess: () => {
      setDraft(undefined);
      void note.refetch();
    },
  });
  if (note.error) return <ErrorNote error={note.error} onRetry={() => void note.refetch()} />;
  if (note.isLoading) return null;
  const value = creditValue(note.data) ? note.data : undefined;
  return (
    <div className="space-y-1 text-sm">
      <CreditLine value={value} />
      {editable &&
        (draft === undefined ? (
          <button
            type="button"
            className="text-accent-text underline underline-offset-2"
            onClick={() => setDraft(value ?? "")}
          >
            {value ? t("Change credit estimate") : t("Add credit estimate")}
          </button>
        ) : (
          <>
            <Field label={t("Provider credits for one order")}>
              <Input
                value={draft}
                inputMode="decimal"
                disabled={save.isPending}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") e.preventDefault();
                }}
              />
            </Field>
            <p className="text-fg2">
              {t(
                "Enter the credits shown by the provider. This note applies to matching requests in this workspace. It does not set a spending limit.",
              )}
            </p>
            {draft && !creditValue(draft) && (
              <p role="alert">{t("Enter a positive number with up to 9 digits and 6 decimal places.")}</p>
            )}
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                busy={save.isPending}
                disabled={!creditValue(draft)}
                onClick={() => save.mutate({ key: setting, value: draft })}
              >
                {t("Save estimate")}
              </Button>
              {value && (
                <Button
                  size="sm"
                  disabled={save.isPending}
                  onClick={() => save.mutate({ key: setting, value: null })}
                >
                  {t("Remove estimate")}
                </Button>
              )}
              <Button size="sm" kind="ghost" disabled={save.isPending} onClick={() => setDraft(undefined)}>
                {t("Cancel")}
              </Button>
            </div>
          </>
        ))}
    </div>
  );
}

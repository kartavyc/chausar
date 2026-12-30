import { useQueryClient } from "@tanstack/react-query";
import { type RefObject, useLayoutEffect, useRef, useState } from "react";
import { asError, EngineError, type Provider, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { continuity, impact } from "./continuity";
import { useBusinessName } from "./where";
import { said } from "./said";

type Disclosure = {
  name: string;
  label?: string;
  warning: string;
  impact?: string;
  note?: string | null;
  account?: string | null;
  action: "connect" | "sign_in" | "allow";
  opener?: RefObject<HTMLElement | null>;
};
type Decision = Disclosure & { answer: (yes: boolean) => void };
type Attempt = {
  signal: AbortSignal;
  review: (disclosure: Disclosure) => Promise<boolean>;
  submit: <T>(send: () => Promise<T>) => Promise<T>;
};

function AccessReview({
  name,
  label = name,
  warning,
  note,
  account,
  action,
  opener,
  answer,
  impact,
}: Decision) {
  const cancel = useRef<HTMLButtonElement>(null);
  const workspace = useBusinessName();
  const grant = action === "allow";
  const signingIn = action === "sign_in";
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && answer(false)}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancel.current?.focus();
      }}
      returnTo={opener}
      title={
        grant
          ? t("Allow {name} in {workspace}?", { name: label, workspace })
          : signingIn
            ? t("Before you sign in to {name}", { name: label })
            : t("Before you connect {name}", { name: label })
      }
      about={warning ? said(name, warning) : undefined}
      width="sm"
      actions={
        <>
          <Button ref={cancel} onClick={() => answer(false)}>
            {t("Cancel")}
          </Button>
          <Button kind={grant ? "danger" : "primary"} onClick={() => answer(true)}>
            {grant
              ? t("Allow for this business")
              : signingIn
                ? t("Agree and sign in")
                : t("Agree and connect")}
          </Button>
        </>
      }
    >
      {account && <p className="font-medium wrap-anywhere">{t("Account · {account}", { account })}</p>}
      {impact && <p>{impact}</p>}
      {grant && (
        <p>
          {t(
            "Agents here can send work to this program and use its account. Waiting work may resume immediately. You can turn access off in AI settings.",
          )}
        </p>
      )}
      {note && <p>{said(name, note)}</p>}
      {signingIn && warning && (
        <p>{t("Signing in may start the program. Review its access again when you connect.")}</p>
      )}
    </Dialog>
  );
}

/** A single pending action, with no agreement retained once it ends. */
export function useAccessAttempt(identity: string, allowed = true) {
  const call = useCall();
  const active = useRef<{ controller: AbortController; submitted: boolean }>(null);
  const [decision, setDecision] = useState<Decision>();
  const [pending, setPending] = useState(false);
  useLayoutEffect(() => () => active.current?.controller.abort(), [call]);
  useLayoutEffect(
    () => () => {
      if (!active.current?.submitted) active.current?.controller.abort();
    },
    [identity, allowed],
  );

  const run = async <T,>(work: (attempt: Attempt) => Promise<T>): Promise<T | undefined> => {
    if (!allowed || active.current) return;
    const controller = new AbortController();
    const { signal } = controller;
    const attempt = { controller, submitted: false };
    active.current = attempt;
    setPending(true);
    try {
      const result = await work({
        signal,
        review: (disclosure) => {
          if (signal.aborted) return Promise.resolve(false);
          return new Promise((resolve) => {
            const stop = () => answer(false);
            const answer = (yes: boolean) => {
              signal.removeEventListener("abort", stop);
              setDecision(undefined);
              resolve(yes && !signal.aborted);
            };
            signal.addEventListener("abort", stop, { once: true });
            setDecision({ ...disclosure, answer });
          });
        },
        submit: (send) => {
          signal.throwIfAborted();
          attempt.submitted = true;
          return send();
        },
      });
      if (!signal.aborted) return result;
    } catch (e) {
      if (!signal.aborted) throw e;
    } finally {
      active.current = null;
      setPending(false);
    }
  };
  return { call, run, pending, dialog: decision && <AccessReview {...decision} /> };
}

function providerIdentity(p: Provider) {
  return JSON.stringify([
    p.id,
    p.kind,
    p.name,
    p.custom,
    p.version,
    p.before_connect,
    p.note,
    p.connected,
    p.works_here,
    p.work_revision,
    continuity(p)?.revision,
    p.answered_at,
    p.state,
    p.account,
    p.base_url,
    p.protocol,
    p.hosts ?? [],
    p.fix?.kind,
  ]);
}

export function useProviderAccess(p: Provider, allowed: boolean, label?: string) {
  const { run, call, ...ui } = useAccessAttempt(providerIdentity(p), allowed);
  const client = useQueryClient();
  const changed = (connection = false) => {
    void client.invalidateQueries({ queryKey: ["providers.list"] });
    return new EngineError({
      code: "conflict",
      message: connection
        ? t("This connection changed. Close this window and open the account again.")
        : t("The program changed. Review its access again."),
      data: connection ? { need: "connection_review" } : undefined,
    });
  };
  const attempt = <T,>(
    provider: Provider,
    action: Disclosure["action"],
    send: (warning: string | undefined, signal: AbortSignal) => Promise<T>,
    opener?: Disclosure["opener"],
  ) =>
    run(async ({ signal, review, submit }) => {
      const { before_connect: warning, name, note, id } = provider;
      const grant = action === "allow";
      const disclosure = grant ? note || warning : warning;
      const effects = action === "sign_in" ? impact(provider, "login") : "";
      if (disclosure || effects) {
        if (
          !(await review({
            name,
            label,
            warning: disclosure || "",
            impact: effects,
            note: grant ? undefined : note,
            account: provider.state !== "needs_sign_in" ? provider.account : null,
            action,
            opener,
          }))
        )
          return;
        // A different window may change the provider before this list is refreshed.
        const list = await call("providers.list", {}, signal);
        const current = list.find((entry) => entry.id === id);
        if (!current || providerIdentity(provider) !== providerIdentity(current))
          throw changed(!!continuity(provider) && action === "sign_in");
      }
      try {
        return await submit(() => send(warning || undefined, signal));
      } catch (e) {
        const need = asError(e).get("need");
        if (need === "agreement" || need === "connection_review") throw changed(need === "connection_review");
        throw e;
      }
    });
  return { ...ui, attempt };
}

export const connectionAgreement = (warning?: string) =>
  warning ? { agreed: true, reviewed_access: warning } : {};

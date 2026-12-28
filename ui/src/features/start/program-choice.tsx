import { useQueryClient } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import { asError, type EngineError, type Provider, useAction, useCall } from "@/engine";
import { useAsk, works } from "@/features/ai/ask";
import { ConnectDialog } from "@/features/ai/connect";
import { nextFor, nextWords } from "@/features/ai/next";
import { ProviderRow } from "@/features/ai/provider-row";
import { said } from "@/features/ai/said";
import { removeWords } from "@/features/ai/stopping";
import { useMayConnectAI } from "@/features/ai/where";
import { t } from "@/i18n";
import { Avatar, Button, Dialog, ErrorNote, IconButton, Menu, Row, confirm } from "@/kit";
import { Ellipsis } from "lucide-react";

type Review = { provider: Provider; action: "connect" | "sign_in" };

function sameAccess(shown: Provider, current?: Provider) {
  return (
    current?.kind === "program" &&
    !current.connected &&
    shown.name === current.name &&
    shown.before_connect === current.before_connect &&
    shown.note === current.note
  );
}

/** First setup uses the engine's disclosure for one attempt at a time. */
export function ProgramChoice({ p, main, plain, onReady }: Parameters<typeof ProviderRow>[0]) {
  const may = useMayConnectAI();
  const call = useCall();
  const client = useQueryClient();
  const talk = useAsk();
  const remove = useAction("providers.remove");
  const [review, setReview] = useState<Review>();
  const [step, setStep] = useState<"set_up" | "sign_in">();
  const [error, setError] = useState<Pick<EngineError, "message" | "recovery">>();
  const [pending, setPending] = useState(false);
  const attempt = useRef<{ request: AbortController; submitted: boolean }>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => () => attempt.current?.request.abort(), []);
  useLayoutEffect(
    () => () => {
      const active = attempt.current;
      if (active && !active.submitted) active.request.abort();
    },
    [may, p.before_connect, p.connected, p.name, p.note, p.state],
  );
  if (review && (!may || !sameAccess(review.provider, p))) setReview(undefined);

  if (!p.before_connect || p.connected) {
    return <ProviderRow key={String(p.connected)} p={p} main={main} plain={plain} onReady={onReady} />;
  }

  const next = nextFor(p);
  const visibleReview = may && review && sameAccess(review.provider, p) ? review : undefined;
  const approve = async (decision: Review) => {
    if (attempt.current) return;
    const request = new AbortController();
    attempt.current = { request, submitted: false };
    setReview(undefined);
    setPending(true);
    setError(undefined);
    try {
      // The visible list may lag a change from another window. Re-read the exact program before using the yes.
      const list = await call("providers.list", {}, request.signal);
      if (request.signal.aborted) return;
      const current = list.find((entry) => entry.id === p.id);
      if (!sameAccess(decision.provider, current) || current?.state === "not_installed") {
        void client.invalidateQueries({ queryKey: ["providers.list"] });
        setError({ message: t("The program changed. Review its access again.") });
        return;
      }
      if (decision.action === "sign_in") {
        setStep("sign_in");
        return;
      }
      attempt.current.submitted = true;
      const connected = await talk.connect({ id: p.id, agreed: true });
      if (!request.signal.aborted && works(connected)) onReady?.(connected);
    } catch (e) {
      if (!request.signal.aborted) setError(asError(e));
    } finally {
      attempt.current = null;
      setPending(false);
    }
  };
  const closeStep = () => setStep(undefined);

  return (
    <>
      <Row
        stack
        lead={<Avatar name={p.name} size={32} />}
        title={p.name}
        sub={p.note && <span className="whitespace-normal">{said(p.name, p.note)}</span>}
        showActions
        actions={
          may && (
            <>
              <Button
                ref={opener}
                aria-haspopup="dialog"
                busy={pending || remove.isPending}
                onClick={() => {
                  setError(undefined);
                  if (next === "set_up") setStep("set_up");
                  else setReview({ provider: p, action: next === "sign_in" ? "sign_in" : "connect" });
                }}
              >
                {nextWords(next === "set_up" || next === "sign_in" ? next : "use")}
                <span className="sr-only">{p.name}</span>
              </Button>
              {p.custom && !pending && (
                <Menu
                  label={t("More for {name}", { name: p.name })}
                  trigger={<IconButton icon={Ellipsis} label={t("More for {name}", { name: p.name })} />}
                  items={[
                    {
                      label: t("Remove it"),
                      danger: true,
                      onSelect: async () => {
                        if (
                          await confirm({
                            title: t("Remove {name}?", { name: p.name }),
                            about: removeWords(),
                            action: t("Remove it"),
                            danger: true,
                          })
                        )
                          remove.mutate({ id: p.id });
                      },
                    },
                  ]}
                />
              )}
            </>
          )
        }
      >
        {error && <ErrorNote error={error} />}
      </Row>
      {may && step && (
        <ConnectDialog
          p={p}
          step={step}
          onFound={closeStep}
          onSettled={closeStep}
          onClose={closeStep}
          onConnect={() => {
            closeStep();
            setReview({ provider: p, action: "connect" });
          }}
        />
      )}
      {visibleReview && (
        <Dialog
          open
          onOpenChange={(open) => !open && setReview(undefined)}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            cancel.current?.focus();
          }}
          returnTo={opener}
          title={
            visibleReview.action === "connect"
              ? t("Before you connect {name}", { name: p.name })
              : t("Before you sign in to {name}", { name: p.name })
          }
          about={
            visibleReview.action === "connect"
              ? said(p.name, p.before_connect)
              : p.note && said(p.name, p.note)
          }
          width="sm"
          actions={
            <>
              <Button ref={cancel} onClick={() => setReview(undefined)}>
                {t("Cancel")}
              </Button>
              <Button kind="primary" onClick={() => void approve(visibleReview)}>
                {visibleReview.action === "connect" ? t("Agree and connect") : t("Agree and sign in")}
              </Button>
            </>
          }
        >
          {visibleReview.action === "connect" && p.note && <p>{said(p.name, p.note)}</p>}
          {visibleReview.action === "sign_in" && (
            <p>{t("Signing in may start the program. Review its access again when you connect.")}</p>
          )}
        </Dialog>
      )}
    </>
  );
}

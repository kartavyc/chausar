import { useEffect, useState } from "react";
import { asError, type OpName, useCall, useOp } from "@/engine";
import { Button, Dialog, Field, Input, confirm } from "@/kit";
import { t } from "@/i18n";
import { said } from "@/i18n/said";

type Turn = { id: string; role: "owner" | "agent"; text: string };
type Page = { turns: Turn[]; before: number | null };
type Review = { destination: string; reviewed: string; turns: Turn[] };
type Copy = {
  id: string;
  destination: string;
  state: "queued" | "sent" | "stopped" | "uncertain" | "purging" | "purged" | "purge_uncertain";
  job_state: string | null;
};

const COPY_STATES: Record<Copy["state"], string> = {
  queued: "Waiting to send",
  sent: "Stored by the service",
  stopped: "Stopped before sending",
  uncertain: "Storage unconfirmed",
  purging: "Waiting for removal",
  purged: "Removal confirmed",
  purge_uncertain: "Removal unconfirmed",
};

export function MemoryService({ id, close }: { id: string; close: () => void }) {
  const call = useCall();
  // The engine advertises these operations before this dialog is opened.
  const invoke = <T,>(op: string, input: object) => call(op as OpName, input as never) as Promise<T>;
  const [origin, setOrigin] = useState("");
  const [page, setPage] = useState<Page>();
  const [turns, setTurns] = useState<Turn[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [review, setReview] = useState<Review>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const selection = { id, origin: origin.trim(), message_ids: selected };
  const history = useOp("memory.service_copies" as OpName, { conversation_id: id } as never, {
    topics: ["conversation_memory_shares", "jobs"],
  });
  const copies = (history.data as Copy[] | undefined) ?? [];

  useEffect(() => {
    let active = true;
    void (call("memory.service_turns" as OpName, { id } as never) as Promise<Page>)
      .then((next) => {
        if (active) {
          setPage(next);
          setTurns(next.turns);
        }
      })
      .catch((e) => {
        if (active) setError(asError(e).message);
      });
    return () => {
      active = false;
    };
  }, [call, id]);

  async function run(work: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(asError(e).message);
    } finally {
      setBusy(false);
    }
  }

  function toggle(turn: string) {
    setSelected((ids) => (ids.includes(turn) ? ids.filter((id) => id !== turn) : [...ids, turn]));
  }

  function remove(copy?: Copy) {
    void run(async () => {
      if (
        !(await confirm({
          title: copy ? t("Remove this memory service copy?") : t("Clear memory service copies?"),
          about: t(
            "Chausar will stop pending shares and ask the services that received copies to remove them.",
          ),
          action: t("Remove copies"),
          danger: true,
        }))
      )
        return;
      if (copy) await invoke("memory.service_revoke", { id: copy.id });
      else await invoke("memory.service_clear", { id });
      await history.refetch();
    });
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && close()}
      title={t("Memory service")}
      width="lg"
      actions={
        <>
          <Button disabled={busy} onClick={review ? () => setReview(undefined) : close}>
            {review ? t("Back") : t("Close")}
          </Button>
          {review ? (
            <Button
              kind="primary"
              busy={busy}
              onClick={() =>
                void run(async () => {
                  await invoke("memory.service_share", { ...selection, reviewed: review.reviewed });
                  setReview(undefined);
                  setSelected([]);
                  await history.refetch();
                })
              }
            >
              {t("Send these turns")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={busy}
              disabled={!selection.origin || !selected.length}
              onClick={() =>
                void run(async () => setReview(await invoke<Review>("memory.service_review", selection)))
              }
            >
              {t("Review selected turns")}
            </Button>
          )}
        </>
      }
    >
      <div className="grid gap-4">
        {(error || history.error) && (
          <p role="alert" className="text-danger">
            {said(error || history.error?.message)}
          </p>
        )}
        {review ? (
          <>
            <div>
              <h3 className="font-medium">{t("Send to")}</h3>
              <p className="break-all font-mono text-sm">{review.destination}</p>
            </div>
            <ul aria-label={t("Exact text to send")} className="grid max-h-72 gap-2 overflow-auto">
              {review.turns.map((turn) => (
                <li key={turn.id}>
                  <TurnText turn={turn} />
                </li>
              ))}
            </ul>
          </>
        ) : (
          <>
            <Field label={t("Memory service origin")}>
              <Input type="url" value={origin} disabled={busy} onChange={(e) => setOrigin(e.target.value)} />
            </Field>
            <p className="text-sm text-fg2">
              {t(
                "Choose finished turns from this chat. Chausar filters likely credentials and shares only the text you review.",
              )}
            </p>
            {page && !turns.length && (
              <p className="text-sm text-fg2">{t("No eligible turns on this page.")}</p>
            )}
            <fieldset disabled={busy} className="grid max-h-64 gap-2 overflow-auto">
              <legend className="sr-only">{t("Choose chat turns")}</legend>
              {turns.map((turn) => (
                <label key={turn.id} className="flex items-start gap-2">
                  <input
                    className="mt-1.5"
                    type="checkbox"
                    checked={selected.includes(turn.id)}
                    disabled={!selected.includes(turn.id) && selected.length >= 24}
                    onChange={() => toggle(turn.id)}
                  />
                  <TurnText turn={turn} />
                </label>
              ))}
            </fieldset>
            {page?.before != null && (
              <Button
                disabled={busy}
                onClick={() =>
                  void run(async () => {
                    const next = await invoke<Page>("memory.service_turns", { id, before: page.before });
                    setPage(next);
                    setTurns((existing) => [...existing, ...next.turns]);
                  })
                }
              >
                {t("Show older turns")}
              </Button>
            )}
            {!!copies.length && (
              <section className="grid gap-2">
                <h3 className="font-medium">{t("Memory service copies")}</h3>
                {copies.map((copy) => {
                  const pending = copy.state === "queued" || copy.state === "purging";
                  const retry = pending && (copy.job_state === "failed" || copy.job_state === "cancelled");
                  const removable = ["queued", "sent", "uncertain"].includes(copy.state);
                  return (
                    <div key={copy.id} className="flex flex-wrap items-center gap-2 rounded border p-2">
                      <div className="min-w-0 grow">
                        <p className="break-all font-mono text-sm">{copy.destination}</p>
                        <p className="text-sm text-fg2">
                          {t(retry ? "Request stopped" : COPY_STATES[copy.state])}
                        </p>
                      </div>
                      {retry && (
                        <Button
                          disabled={busy}
                          onClick={() =>
                            void run(async () => {
                              await invoke("memory.service_retry", { id: copy.id });
                              await history.refetch();
                            })
                          }
                        >
                          {t("Retry")}
                        </Button>
                      )}
                      {removable && (
                        <Button disabled={busy} onClick={() => remove(copy)}>
                          {t("Remove copy")}
                        </Button>
                      )}
                    </div>
                  );
                })}
                {copies.some((c) => ["queued", "sent", "uncertain"].includes(c.state)) && (
                  <Button disabled={busy} onClick={() => remove()}>
                    {t("Clear memory service copies")}
                  </Button>
                )}
              </section>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}

function TurnText({ turn }: { turn: Turn }) {
  return (
    <div className="min-w-0">
      <span className="block text-xs text-fg2">{turn.role === "owner" ? t("You") : t("Agent reply")}</span>
      <span className="whitespace-pre-wrap break-words text-sm">{turn.text}</span>
    </div>
  );
}

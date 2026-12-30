import { useLayoutEffect, useRef, useState } from "react";
import type { GenerateInput, Generation, Quote } from "@/contracts";
import { asError, EngineError, useCall, useHas } from "@/engine";
import { t } from "@/i18n";
import { toast } from "@/kit";

type Review = {
  request: string;
  quote: Quote;
  key?: string;
  previous?: Generation;
  changed?: boolean;
  another?: boolean;
  lost?: boolean;
  missing?: boolean;
};

// Keep the quote in memory only. The engine reconstructs the same order after a
// restart, including a confirmation that was still in flight when the editor closed.
export function useDirectOrder(input: GenerateInput, close: () => void, made?: (g: Generation) => void) {
  const call = useCall();
  const supported = useHas("content.generation_review");
  const request = JSON.stringify(input);
  const [review, setReview] = useState<Review>();
  const [error, fail] = useState<EngineError>();
  const [busy, pending] = useState(false);
  const active = useRef<AbortController | null>(null);
  const current = review?.request === request ? review : undefined;
  useLayoutEffect(() => () => active.current?.abort(), []);

  function reset() {
    active.current?.abort();
    active.current = null;
    setReview(undefined);
    fail(undefined);
    pending(false);
  }

  async function run(action: (signal: AbortSignal) => Promise<void>) {
    if (active.current) return;
    const controller = new AbortController();
    active.current = controller;
    pending(true);
    fail(undefined);
    try {
      await action(controller.signal);
    } catch (e) {
      if (!controller.signal.aborted) fail(asError(e));
    } finally {
      if (!controller.signal.aborted) {
        active.current = null;
        pending(false);
      }
    }
  }

  async function price(signal: AbortSignal, changed?: Quote, repeat?: string) {
    const quote = changed ?? (await call("content.generate_quote", input, signal));
    if (signal.aborted) return;
    const base = { request, quote, changed: !!changed };
    setReview(base);
    if (!quote.paid || !supported) return;
    const result = await call("content.generation_review", { ...input, expected_quote: quote }, signal);
    if (signal.aborted) return;
    const previous = result.previous ?? undefined;
    setReview({
      ...base,
      key: result.order_key ?? undefined,
      previous,
      another: !!repeat && (!previous || previous.id === repeat) && !!result.order_key,
    });
  }

  function check() {
    const id = current?.previous?.id;
    if (current && id) {
      void run(async (signal) => {
        const previous = await call("content.generation_get", { id }, signal);
        if (!signal.aborted && previous.id === id) setReview({ request, quote: current.quote, previous });
      });
      return;
    }
    if (!current?.lost || !current.key) return;
    void run(async (signal) => {
      const result = await call("content.generation_review", { ...input, order_key: current.key }, signal);
      if (signal.aborted) return;
      // A missing reply is never permission to submit. Even a negative lookup
      // might race the first request. A fresh price review will reuse its key.
      setReview(
        result.previous
          ? { request, quote: current.quote, previous: result.previous }
          : { ...current, missing: true },
      );
    });
  }

  function confirm() {
    if (!current || current.lost || (current.previous && !current.another)) return;
    const { key, quote } = current;
    if (quote.paid && (!supported || !key)) return;
    void run(async (signal) => {
      let result;
      try {
        result = await call(
          "content.generate",
          {
            ...input,
            confirm_cost: true,
            expected_quote: quote,
            ...(key && { order_key: key }),
          },
          signal,
        );
        if (signal.aborted) return;
        if (!result.needs_confirmation && (!result.generation?.id || result.generation.kind !== input.kind))
          throw new EngineError({ code: "unavailable", message: t("The generation could not be found.") });
      } catch (e) {
        if (!signal.aborted && quote.paid) setReview({ request, quote, key, lost: true });
        throw e;
      }
      if (result.needs_confirmation) {
        await price(signal, result.quote);
        return;
      }
      const generation = result.generation!;
      toast({
        title:
          generation.state === "queued"
            ? t("It is being made. It goes to the library when done.")
            : t("This order is already in Generations. Check its status there."),
        tone: "done",
      });
      close();
      made?.(generation);
    });
  }

  return {
    current,
    supported,
    busy,
    error,
    reset,
    check,
    confirm,
    useExisting:
      made && current?.previous
        ? () => {
            close();
            made(current.previous!);
          }
        : undefined,
    ask: (repeat?: string) => void run((signal) => price(signal, undefined, repeat)),
  };
}

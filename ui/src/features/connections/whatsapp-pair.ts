import type { WhatsAppPairing } from "@/contracts";

export type PairingState =
  WhatsAppPairing | { state: "recovery"; attempt: string; session: string } | { state: "cleaned" };

// Keep the QR out of query caches and discard it on disconnect, timeout, or close.
// The engine owns the absolute deadline. Use its remaining interval so that a
// different clock on the screen cannot keep an old QR visible.
export function watchPairing(
  check: (signal: AbortSignal) => Promise<PairingState>,
  show: (result: PairingState | null) => void,
  failed: (error: unknown) => void,
) {
  const abort = new AbortController();
  let refresh: ReturnType<typeof setTimeout>;
  let hide: ReturnType<typeof setTimeout>;
  async function tick() {
    const started = Date.now();
    try {
      const result = await check(abort.signal);
      if (abort.signal.aborted) return;
      clearTimeout(hide);
      if (result.state !== "pending") {
        show(result);
        return;
      }
      const left = result.remaining_ms - (Date.now() - started);
      show(left > 0 ? result : null);
      if (result.png && left > 0) hide = setTimeout(() => show(null), Math.min(left, 8000));
      refresh = setTimeout(tick, Math.min(Math.max(left, 250), 3000));
    } catch (error) {
      if (abort.signal.aborted) return;
      clearTimeout(hide);
      show(null);
      failed(error);
    }
  }
  void tick();
  return () => {
    abort.abort();
    clearTimeout(hide);
    clearTimeout(refresh);
  };
}

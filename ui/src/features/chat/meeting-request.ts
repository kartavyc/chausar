import { useRef, useState } from "react";
import { asError, type EngineError } from "@/engine";

// Call directly. Expiring links, transcripts and drafts have no place in a query or mutation cache.
export function useRequest(onError?: () => void) {
  const [busy, setBusy] = useState(false);
  const [error, problem] = useState<EngineError>();
  const running = useRef(false);
  async function run(work: () => Promise<void>) {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    problem(undefined);
    try {
      await work();
    } catch (e) {
      onError?.();
      problem(asError(e));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }
  return { busy, error, run };
}

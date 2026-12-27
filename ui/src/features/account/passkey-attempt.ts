type Intent =
  | { mode: "sign_in"; email: string }
  | { mode: "enroll"; account_id: string; session: string; label: string }
  | { mode: "remove"; account_id: string; session: string; id: string };

export type Setup = {
  account_id: string | null;
  session: string | null;
  keys: { id: string; label: string; created_at: number }[];
  email_proof: boolean;
  can_sign_in: boolean;
  limit: number;
};

type Terminal = { state: "complete"; mode: Intent["mode"] } | { state: "cancelled" | "expired" | "rejected" };

type Request =
  | { action: "setup" }
  | { action: "start"; intent: Intent }
  | { action: "finish" | "cancel"; attempt: string };

type Result =
  | Terminal
  | { state: "setup"; setup: Setup }
  | { state: "started"; attempt: string; browser: boolean }
  | { state: "waiting" };

export type PasskeyCall = (request: Request) => Promise<Result>;

export function passkeyAttempt(
  request: PasskeyCall,
  intent: Intent,
  verifyConnection: () => Promise<boolean>,
  onBrowser: () => void,
) {
  let cancelled = false;
  let started: string | undefined;
  let cancellation: Promise<Result> | undefined;
  let wake: (() => void) | undefined;
  const cancelNative = (attempt: string) => (cancellation ??= request({ action: "cancel", attempt }));
  const pause = () =>
    new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, 750);
      wake = () => {
        clearTimeout(timer);
        resolve();
      };
    });

  async function run(): Promise<Terminal> {
    try {
      if (!(await verifyConnection()) || cancelled) return { state: "cancelled" };
      const opened = await request({ action: "start", intent });
      if (opened.state !== "started" || !opened.attempt) throw "engine";
      started = opened.attempt;
      if (opened.browser && !cancelled) onBrowser();
      let wait = opened.browser;
      while (!cancelled) {
        if (wait) await pause();
        if (cancelled) break;
        if (!(await verifyConnection()) || cancelled) break;
        const result = await request({ action: "finish", attempt: started });
        if (result.state === "complete") return result;
        if (cancelled) break;
        switch (result.state) {
          case "cancelled":
          case "expired":
          case "rejected":
            return result;
          case "waiting":
            wait = true;
            break;
          default:
            throw "engine";
        }
      }
      const result = await cancelNative(started);
      if (result.state === "cancelled" || result.state === "expired") return result;
      throw "engine";
    } catch (error) {
      if (started) await cancelNative(started).catch(() => {});
      throw error;
    } finally {
      started = undefined;
      wake = undefined;
    }
  }

  return {
    result: run(),
    cancel() {
      cancelled = true;
      // A finish call may still be waiting for its native reply.
      if (started) void cancelNative(started).catch(() => {});
      wake?.();
    },
  };
}

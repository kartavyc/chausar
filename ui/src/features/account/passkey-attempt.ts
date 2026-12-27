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
  | { action: "start"; attempt: string; intent: Intent }
  | { action: "finish" | "cancel"; attempt: string };

type Result =
  Terminal | { state: "setup"; setup: Setup } | { state: "started"; browser: boolean } | { state: "waiting" };

export type PasskeyCall = (request: Request) => Promise<Result>;

export function passkeyAttempt(
  request: PasskeyCall,
  intent: Intent,
  verifyConnection: () => Promise<boolean>,
  onBrowser: () => void,
) {
  const attempt = crypto.randomUUID();
  let cancelled = false;
  let submitted = false;
  let cancellation: Promise<Result> | undefined;
  let wake: (() => void) | undefined;
  const cancelNative = () => (cancellation ??= request({ action: "cancel", attempt }));
  const stopped = async (): Promise<Terminal> => {
    const result = await cancelNative();
    if (result.state === "cancelled" || result.state === "expired") return result;
    throw "engine";
  };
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
      submitted = true;
      const opened = await request({ action: "start", attempt, intent });
      if (cancelled) return await stopped();
      if (opened.state !== "started") throw "engine";
      if (opened.browser) onBrowser();
      let wait = opened.browser;
      while (!cancelled) {
        if (wait) await pause();
        if (cancelled) break;
        if (!(await verifyConnection()) || cancelled) break;
        const result = await request({ action: "finish", attempt });
        if (cancelled) break;
        switch (result.state) {
          case "complete":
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
      return await stopped();
    } catch (error) {
      if (cancelled && submitted) return await stopped();
      if (submitted) await cancelNative().catch(() => {});
      throw error;
    } finally {
      submitted = false;
      wake = undefined;
    }
  }

  return {
    result: run(),
    cancel() {
      cancelled = true;
      // Native can invalidate this ID while either Start or Finish is waiting.
      if (submitted) void cancelNative().catch(() => {});
      wake?.();
    },
  };
}

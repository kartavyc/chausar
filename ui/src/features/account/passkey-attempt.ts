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

export function passkeyAttempt(request: PasskeyCall, intent: Intent, onBrowser: () => void) {
  let cancelled = false;
  let started: string | undefined;
  let wake: (() => void) | undefined;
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
      const opened = await request({ action: "start", intent });
      if (opened.state !== "started" || !opened.attempt) throw "engine";
      started = opened.attempt;
      if (opened.browser && !cancelled) onBrowser();
      let wait = opened.browser;
      for (;;) {
        if (wait && !cancelled) await pause();
        const result = await request({ action: cancelled ? "cancel" : "finish", attempt: started });
        switch (result.state) {
          case "complete":
          case "cancelled":
          case "expired":
          case "rejected":
            return result;
          case "waiting":
            if (cancelled) throw "engine";
            wait = true;
            break;
          default:
            throw "engine";
        }
      }
    } catch (error) {
      if (started) await request({ action: "cancel", attempt: started }).catch(() => {});
      throw error;
    } finally {
      wake = undefined;
    }
  }

  return {
    result: run(),
    cancel() {
      cancelled = true;
      wake?.();
    },
  };
}

type Terminal = "signed_in" | "cancelled" | "expired" | "rejected" | "failed";
export type Progress = "waiting" | "checking";
type Request =
  | { action: "setup" }
  | { action: "start"; domain: string }
  | { action: "finish" | "cancel"; attempt: string };
export type SignInResult =
  | { state: "setup"; domain: string | null }
  | { state: "started"; attempt: string }
  | { state: Progress | Terminal };
export type SignInRequest = (request: Request) => Promise<SignInResult>;

export function organizationAttempt(
  request: SignInRequest,
  domain: string,
  onProgress: (progress: Progress) => void,
) {
  let cancelled = false;
  let wake: (() => void) | undefined;
  let attempt: string | undefined;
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
      const opened = await request({ action: "start", domain });
      if (opened.state !== "started" || !opened.attempt) throw "engine";
      attempt = opened.attempt;
      let state: Progress = "waiting";
      for (;;) {
        if (!cancelled) {
          onProgress(state);
          await pause();
        }
        const response = await request({ action: cancelled ? "cancel" : "finish", attempt });
        switch (response.state) {
          case "waiting":
          case "checking":
            state = response.state;
            break;
          case "signed_in":
          case "cancelled":
          case "expired":
          case "rejected":
          case "failed":
            return response.state;
          default:
            throw "engine";
        }
      }
    } catch (error) {
      if (attempt) await request({ action: "cancel", attempt }).catch(() => {});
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

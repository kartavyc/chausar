import { useEffect, useRef, useState } from "react";
import { asError, type EngineError, type Output, useCall, useHas } from "@/engine";
import { cleanName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";

type Review = Output<"computer.review_window">;
type Choice = {
  app: string;
  revision: number;
  review: Review;
  token: number;
};

/** Keep titles out of drafts, messages and the query cache. Once chosen,
 * losing a review must never switch the question back to app control. */
export function useWindowReview(app: string | undefined, revision: number | undefined, available: boolean) {
  const supported = useHas("computer.review_window");
  const call = useCall();
  const [only, restrict] = useState(false);
  const [choice, set] = useState<Choice>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState<EngineError>();
  const generation = useRef(0);
  const ready = supported && available && !!app && revision !== undefined;
  const invalidate = () => {
    generation.current++;
    wait(false);
    set(undefined);
    fail(undefined);
  };
  const [scope, move] = useState({ app, revision, ready, call });
  if (scope.app !== app || scope.revision !== revision || scope.ready !== ready || scope.call !== call) {
    move({ app, revision, ready, call });
    wait(false);
    set(undefined);
    fail(undefined);
  }
  useEffect(() => {
    const cancel = () => generation.current++;
    const clear = () => invalidate();
    window.addEventListener("blur", clear);
    return () => {
      cancel();
      window.removeEventListener("blur", clear);
    };
  }, [scope]);
  useEffect(() => {
    if (!choice) return;
    const timer = window.setTimeout(invalidate, 60_000);
    return () => window.clearTimeout(timer);
  }, [choice]);

  const review = async () => {
    if (!ready || busy) return;
    restrict(true);
    invalidate();
    wait(true);
    const token = generation.current;
    try {
      const result = await call("computer.review_window", { instance: app, revision });
      if (token === generation.current) set({ app, revision, review: result, token });
    } catch (e) {
      if (token === generation.current) fail(asError(e));
    } finally {
      if (token === generation.current) wait(false);
    }
  };
  const target =
    only && ready && choice?.app === app && choice.revision === revision ? choice.review : undefined;

  const panel = (disabled: boolean) =>
    ready || only ? (
      <div className="space-y-2 text-sm">
        {only && (
          <div role="status" className="space-y-1">
            {target ? (
              <>
                <p className="font-medium break-words">
                  <bdi>{cleanName(target.window.app)}</bdi> · <bdi>{cleanText(target.window.title)}</bdi>{" "}
                  <span className="text-fg2">#{target.window.id}</span>
                </p>
                <p className="text-fg2">
                  {t(
                    "For up to one minute after sending, the agent can read text and take pictures of this window. It cannot click or type. Keep Chausar in front.",
                  )}
                </p>
              </>
            ) : !busy && !error ? (
              <p>{t("Review the window again before sending.")}</p>
            ) : null}
          </div>
        )}
        {error && <ErrorNote error={error} />}
        <div className="flex flex-wrap gap-2">
          <Button size="sm" disabled={disabled || !ready} busy={busy} onClick={() => void review()}>
            {only ? t("Review window again") : t("Ask about one window")}
          </Button>
          {only && (
            <Button
              kind="ghost"
              size="sm"
              disabled={disabled}
              onClick={() => {
                invalidate();
                restrict(false);
              }}
            >
              {t("Use app controls instead")}
            </Button>
          )}
        </div>
      </div>
    ) : null;
  return {
    only,
    panel,
    blocked: only && !target,
    instance: only ? target?.instance : app,
    current: () => !only || (!!target && generation.current === choice?.token),
    invalidate,
  };
}

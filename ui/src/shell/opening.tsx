import { useEngine, useStatus } from "@/engine";
import { type Server, selectComputer, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { toast } from "@/kit/toast";
import { Button } from "@/kit/button";
import { cx } from "@/kit/cx";
import { Logo } from "@/kit/logo";
import { useStartupAnimation } from "@/kit/startup-motion";
import { ErrorNote } from "@/kit/states";
import { Spinner } from "@/kit/status";
import { Attempt, ConnectionHelp } from "./connection";
import { serverLabel } from "./server-choice";
import { go } from "./router";

/** A failed or empty remote login must never strand the desktop on that server. */
export function ReturnHome({ server }: { server: Server }) {
  const home = window.__CHAUSAR__;
  if (!home || home.url === server.url) return null;
  return (
    <Button
      className="mt-4"
      onClick={() => {
        const target = servers
          .get()
          .servers.find((s) => !s.login && s.url === home.url && s.token === home.token);
        if (!target || !selectComputer(target)) {
          toast(t("Could not save this choice. Check storage on this device and try again."));
          return;
        }
        go(new URLSearchParams(window.location.search).get("compact") === "1" ? "/?compact=1" : "/", {
          replace: true,
        });
      }}
    >
      {t("Return to this computer")}
    </Button>
  );
}

export function Opening({
  server,
  error,
  retry,
}: {
  server: Server;
  error: Error | null;
  retry?: () => void;
}) {
  const status = useStatus();
  const engine = useEngine();
  const animate = useStartupAnimation();
  const trouble = status.state === "connecting" && (status.attempt > 1 || !navigator.onLine);
  return (
    <main
      data-startup-screen=""
      data-startup-animation={animate ? "on" : "off"}
      className="mx-auto flex h-full max-w-sm flex-col items-center justify-center px-6 text-center"
      aria-live="polite"
    >
      <Logo size={36} className="mb-5" />
      {error && !trouble ? (
        <ErrorNote
          error={{
            message: error.message,
            recovery: t("Try again. If it keeps happening, restart Chausar."),
          }}
          onRetry={retry ?? engine.retryNow}
        />
      ) : trouble ? (
        <>
          <p className="font-medium">{t("{name} is not answering", { name: serverLabel(server) })}</p>
          <div className="my-2 max-w-sm">
            <ConnectionHelp />
          </div>
          <Attempt status={status} />
          <Button className="mt-4" onClick={engine.retryNow}>
            {t("Try now")}
          </Button>
        </>
      ) : (
        <p className={cx("flex items-center gap-2 text-fg2", animate && "anim-startup")}>
          {animate && <Spinner />}
          {t("Opening")}
        </p>
      )}
      <ReturnHome server={server} />
    </main>
  );
}

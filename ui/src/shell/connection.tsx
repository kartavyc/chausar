import { WifiOff } from "lucide-react";
import { useState } from "react";
import { type Status, useEngine, useStatus } from "@/engine";
import { privateOnly } from "@/engine/network";
import { type Server, canSeparate, openServer, selectComputer } from "@/engine/servers";
import { availableComputers, localComputer } from "@/features/agents/computer-list";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { duration } from "@/kit/format";
import { useNow } from "@/kit/time";
import { go } from "./router";
import { serverLabel } from "./server-choice";

type Connecting = Extract<Status, { state: "connecting" }>;

export function ConnectionHelp() {
  return (
    <p className="text-sm text-fg2">
      {navigator.onLine
        ? t(
            "Check that the computer running Chausar is awake. If you use a private network, reconnect to it.",
          )
        : t("Check Wi-Fi or mobile data, then try again.")}
    </p>
  );
}

export function Attempt({ status }: { status: Connecting }) {
  const now = useNow(true);
  if (status.paused) return <span className="text-sm text-fg2">{t("Automatic retries paused")}</span>;
  const wait = status.nextAt ? Math.ceil((status.nextAt - now) / 1000) : 0;
  return (
    <span className="nums text-sm text-fg2">
      {wait > 0 ? t("Next try in {n}s", { n: wait }) : t("Connecting, try {n}", { n: status.attempt + 1 })}
    </span>
  );
}

/** Keep the current view readable while the authenticated channel recovers. */
export function Offline() {
  const status = useStatus();
  if (status.state !== "connecting" || status.since === null) return null;
  return <Interrupted status={status} since={status.since} />;
}
function Interrupted({ status, since }: { status: Connecting; since: number }) {
  const engine = useEngine();
  const [more, setMore] = useState(false);
  const now = useNow(true);
  if (!status.paused && now - since < 1000) return null;
  return (
    <div className="shrink-0 border-b border-line bg-inner px-4 py-2 text-sm">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <WifiOff size={16} aria-hidden />
        <div className="min-w-0 flex-1">
          <p role="status" className="font-medium">
            {navigator.onLine ? t("Chausar is not responding") : t("This device is offline")}
          </p>
          <Attempt status={status} />
        </div>
        <Button size="sm" kind="ghost" aria-expanded={more} onClick={() => setMore(!more)}>
          {t("Details")}
        </Button>
        <Button size="sm" onClick={engine.retryNow}>
          {t("Try now")}
        </Button>
      </div>
      {more && (
        <div className="mt-2 space-y-1">
          <p>
            {t(
              "Disconnected {time} ago. You can still read the open page. New actions wait for you to try again.",
              { time: duration(now - since) },
            )}
          </p>
          <ConnectionHelp />
        </div>
      )}
    </div>
  );
}

/** A fresh document cannot infer a desk from the last computer used elsewhere. */
export function RecoverWindow({ saved }: { saved: Server[] }) {
  const [failed, setFailed] = useState(false);
  const host = window.__CHAUSAR__!;
  const compact = new URLSearchParams(window.location.search).get("compact") === "1";
  const choices = availableComputers(saved, host, privateOnly());
  const separate = saved.filter((s) => s.login && canSeparate(s.url, [s]));
  return (
    <main className="mx-auto flex h-full max-w-sm flex-col gap-3 overflow-y-auto px-6 py-6">
      <h1 className="mt-auto text-lg font-semibold">{t("Choose a computer")}</h1>
      {[...choices, ...separate].map((server) => (
        <Button
          key={server.id}
          className="h-auto min-h-8 whitespace-normal break-all last:mb-auto"
          onClick={() => {
            if (server.login) return setFailed(!openServer(server));
            if (!selectComputer(server)) return setFailed(true);
            go(compact ? "/?compact=1" : "/", { replace: true });
          }}
        >
          {server.login
            ? serverLabel(server)
            : localComputer(server, host)
              ? t("This computer")
              : new URL(server.url).host}
        </Button>
      ))}
      {failed && (
        <p role="alert">{t("Could not save this choice. Check storage on this device and try again.")}</p>
      )}
    </main>
  );
}

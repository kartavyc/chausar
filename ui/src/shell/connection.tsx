import { WifiOff } from "lucide-react";
import { useState } from "react";
import { type Status, useEngine, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { duration } from "@/kit/format";
import { useNow } from "@/kit/time";

type Connecting = Extract<Status, { state: "connecting" }>;

export function ConnectionHelp() {
  return (
    <p className="text-sm text-fg2">
      {navigator.onLine
        ? t(
            "Check that the computer running Chausar is awake. If you use a private network, reconnect to it.",
          )
        : t("Check Wi-Fi or mobile data. Chausar will retry when the network returns.")}
    </p>
  );
}

export function Attempt({ status }: { status: Connecting }) {
  const now = useNow(true);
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
  if (now - since < 1000) return null;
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

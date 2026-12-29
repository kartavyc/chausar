import { useEffect, useRef, useState } from "react";
import type { Output } from "@/engine";
import { engineFetch } from "@/engine/network";
import { type Server, currentServer, removeServer, savedUnchanged, servers } from "@/engine/servers";
import { t, tn } from "@/i18n";
import { Button } from "@/kit/button";
import { Dialog } from "@/kit/overlay";
import { toast } from "@/kit/toast";
import { serverLabel } from "./server-choice";

type Review = Output<"devices.preview_leave_server">;

function current(server: Server) {
  const saved = servers.get();
  const active = currentServer(saved);
  return (
    active?.id === server.id &&
    active.url === server.url &&
    active.token === server.token &&
    active.login?.key === server.login?.key &&
    window.__CHAUSAR__?.url !== server.url &&
    savedUnchanged(saved)
  );
}

// A successful leave closes this very socket. Use the original login over HTTP
// for both calls, without a workspace, redirects or automatic retries.
async function request(server: Server, revision?: string) {
  if (!current(server)) throw new Error("changed");
  return engineFetch(
    server.url,
    revision ? "/api/op/devices.leave_server" : "/api/op/devices.preview_leave_server",
    {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: "Bearer " + server.token },
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
      signal: AbortSignal.timeout(10000),
      body: JSON.stringify({ revision }),
    },
  );
}

export async function reviewLeave(server: Server, device: string) {
  const response = await request(server);
  const review: Review = response.ok && (await response.json()).ok;
  const count = (n: number) => Number.isSafeInteger(n) && n >= 0;
  if (
    !review ||
    review.device_id !== device ||
    typeof review.member_name !== "string" ||
    typeof review.linked !== "boolean" ||
    !count(review.devices) ||
    !review.devices ||
    !count(review.invitations) ||
    !count(review.client_keys) ||
    typeof review.revision !== "string" ||
    !/^[a-f0-9]{64}$/.test(review.revision) ||
    !current(server)
  )
    throw new Error("changed");

  return {
    review,
    async leave() {
      const result = await request(server, review.revision);
      // A 401 could also mean the owner removed only this device.
      if (result.status === 409) return "changed";
      if (!result.ok || (await result.json()).ok?.ok !== true) return "unconfirmed";
      if (current(server)) removeServer(server);
      return "left";
    },
  };
}

type Reviewed = Awaited<ReturnType<typeof reviewLeave>>;

export function LeaveServer({
  server,
  device,
  disabled,
}: {
  server: Server;
  device: string;
  disabled: boolean;
}) {
  const [plan, setPlan] = useState<Reviewed>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  async function run() {
    setBusy(true);
    setError("");
    try {
      if (!plan) {
        setPlan(await reviewLeave(server, device));
        return;
      }
      const result = await plan.leave();
      if (result === "changed") setError(t("Your server access changed. Review it again before leaving."));
      if (result === "unconfirmed") throw new Error("unconfirmed");
    } catch {
      const message = plan
        ? t("Leaving was not confirmed. Review again if connected, or ask the owner to check your access.")
        : t("Could not check your membership. Check the connection and try again.");
      // The server may have closed our socket before the HTTP reply was lost.
      // In that case the access screen is already gone.
      if (mounted.current) setError(message);
      else if (plan && current(server)) toast({ title: message, tone: "trouble", stay: true });
    } finally {
      if (plan) setPlan(undefined);
      setBusy(false);
    }
  }
  const review = plan?.review;
  return (
    <>
      <Button kind="danger" disabled={disabled} busy={busy && !plan} onClick={() => void run()}>
        {t("Leave server")}
      </Button>
      {error && (
        <p role="alert" className="w-full text-sm text-fail">
          {error}
        </p>
      )}
      {review && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open && !busy) setPlan(undefined);
          }}
          title={t("Leave this server?")}
          actions={
            <>
              <Button disabled={busy} onClick={() => setPlan(undefined)}>
                {t("Cancel")}
              </Button>
              <Button kind="danger" disabled={disabled} busy={busy} onClick={() => void run()}>
                {t("Leave server")}
              </Button>
            </>
          }
        >
          <div className="space-y-3 break-words">
            <p className="font-medium">
              <bdi>{review.member_name}</bdi> · <bdi>{serverLabel(server)}</bdi>
              <br />
              <bdi>{server.url}</bdi>
            </p>
            <p>
              {review.linked
                ? tn(
                    review.devices,
                    "Your membership ends on 1 linked device.",
                    "Your membership ends on all {n} linked devices.",
                  )
                : t(
                    "Your membership ends for this login and all its copies. Separate logins stay connected.",
                  )}
            </p>
            <p>
              {t(
                "You lose access to every workspace on this server, including personal chats. Your work stays on the server. You need a new invitation to return.",
              )}
            </p>
            {!!review.invitations && (
              <p>
                {tn(
                  review.invitations,
                  "1 unused invitation will stop working.",
                  "{n} unused invitations will stop working.",
                )}
              </p>
            )}
            {!!review.client_keys && (
              <p>
                {tn(
                  review.client_keys,
                  "1 app key using your access will stop working.",
                  "{n} app keys using your access will stop working.",
                )}
              </p>
            )}
            <p>{t("To disconnect only this login, cancel and choose Sign out.")}</p>
          </div>
        </Dialog>
      )}
    </>
  );
}

import { useEffect, useRef, useState } from "react";
import { useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { organizationAttempt, type Progress, type SignInRequest } from "./organization-attempt";

type Shell = {
  core?: {
    invoke: (
      command: "desktop_organization_sign_in",
      args: { address: string; request: Parameters<SignInRequest>[0] },
    ) => ReturnType<SignInRequest>;
  };
};

function message(reason: unknown) {
  switch (reason) {
    case "browser":
      return t("Could not open your browser. Check your default browser and try again.");
    case "busy":
      return t("Finish or cancel any organization sign-in in another window before trying again.");
    case "changed":
      return t("Organization sign-in settings changed. Check the organization and try again.");
    case "setup":
      return t("Organization sign-in needs setup on this computer.");
    case "expired":
      return t("This sign-in attempt ended. Start again for a new browser link.");
    case "rejected":
      return t("Google could not confirm a verified account from this organization. Try your work account.");
    default:
      return t("Could not finish organization sign-in. Check the connection and try again.");
  }
}

export function OrganizationSignIn({ refresh }: { refresh: () => void }) {
  if (typeof window === "undefined") return null;
  return <DesktopSignIn refresh={refresh} />;
}

function DesktopSignIn({ refresh }: { refresh: () => void }) {
  const server = useCurrentServer();
  const local = window.__CHAUSAR__;
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  if (!invoke || local?.platform !== "desktop" || server.url !== local.url || server.token !== local.token)
    return null;
  return <OrganizationWindow key={server.url} address={server.url} invoke={invoke} refresh={refresh} />;
}

function OrganizationWindow({
  address,
  invoke,
  refresh,
}: {
  address: string;
  invoke: NonNullable<Shell["core"]>["invoke"];
  refresh: () => void;
}) {
  const [domain, setDomain] = useState<string | null>();
  const [phase, setPhase] = useState<Progress | "opening" | "cancelling">();
  const [failure, setFailure] = useState<string>();
  const [cancelled, setCancelled] = useState(false);
  const active = useRef<ReturnType<typeof organizationAttempt> | undefined>(undefined);
  const live = useRef(false);
  useEffect(() => {
    live.current = true;
    let removed = false;
    void invoke("desktop_organization_sign_in", { address, request: { action: "setup" } })
      .then((result) => {
        if (!removed && result.state === "setup") setDomain(result.domain);
      })
      .catch(() => {
        // Earlier native shells and engines do not have this setting.
      });
    return () => {
      removed = true;
      live.current = false;
      active.current?.cancel();
      active.current = undefined;
    };
  }, [address, invoke]);

  async function start() {
    if (active.current || !domain) return;
    setFailure(undefined);
    setCancelled(false);
    setPhase("opening");
    const attempt = organizationAttempt(
      (request) => invoke("desktop_organization_sign_in", { address, request }),
      domain,
      (progress) => {
        if (live.current) setPhase(progress);
      },
    );
    active.current = attempt;
    try {
      const result = await attempt.result;
      if (active.current !== attempt) return;
      if (result === "signed_in") refresh();
      else if (result === "cancelled") setCancelled(true);
      else setFailure(message(result));
    } catch (error) {
      if (active.current === attempt) {
        setFailure(message(error));
        if (error === "changed" || error === "setup") {
          const result = await invoke("desktop_organization_sign_in", {
            address,
            request: { action: "setup" },
          }).catch(() => undefined);
          if (active.current === attempt && result?.state === "setup") setDomain(result.domain);
        }
        refresh();
      }
    } finally {
      if (active.current === attempt) {
        active.current = undefined;
        setPhase(undefined);
      }
    }
  }
  if (domain === undefined) return null;
  return (
    <div className="space-y-2 border-t border-line pt-4">
      <h3 className="font-medium">{t("Organization sign-in")}</h3>
      {domain ? (
        <>
          <p className="text-fg2">
            {t("Use your {domain} Google Workspace account in your browser.", { domain })}
          </p>
          {phase ? (
            <div className="space-y-2">
              <p role="status" className="text-fg2">
                {phase === "waiting"
                  ? t("Finish signing in in your browser.")
                  : phase === "checking"
                    ? t("Checking your organization account…")
                    : phase === "cancelling"
                      ? t("Cancelling organization sign-in…")
                      : t("Opening your browser…")}
              </p>
              <Button
                disabled={phase === "cancelling"}
                onClick={() => {
                  setPhase("cancelling");
                  active.current?.cancel();
                }}
              >
                {t("Cancel")}
              </Button>
            </div>
          ) : (
            <Button onClick={() => void start()}>{t("Sign in with Google Workspace")}</Button>
          )}
          {failure && <p role="alert">{failure}</p>}
          {cancelled && <p role="status">{t("Organization sign-in was cancelled.")}</p>}
        </>
      ) : (
        <p className="text-fg2">{t("Organization sign-in needs setup on this computer.")}</p>
      )}
    </div>
  );
}

import { useCallback, useEffect, useRef, useState } from "react";
import { useCurrentServer, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Section, confirm } from "@/kit";

type Request =
  | { action: "list" | "create" }
  | { action: "start"; id: number }
  | { action: "open" | "stop" | "restart"; id: number; run: number };
type Snapshot = { rows: { id: number; run: number | null; occupied: boolean }[]; limit: number };
type Invoke = (
  command: "local_engines",
  args: { address: string; token: string; request: Request },
) => Promise<Snapshot>;

function problem(error: unknown) {
  switch (error) {
    case "busy":
      return t("A local server is changing. Wait a moment and refresh the list.");
    case "changed":
      return t("The server changed. Refresh the list before choosing again.");
    case "pages":
      return t("Opening a server needs the desktop app with its web pages installed.");
    case "open":
      return t("Could not open the private window. Close it if it is still open and try again.");
    case "start":
      return t(
        "Could not start this server. Refresh the list and try starting it again. Its data is still here.",
      );
    case "stop":
      return t("The server has not confirmed it stopped. Refresh the list before trying again.");
    case "folder":
      return t("Could not check the local server folders. Check your storage and permissions, then refresh.");
    default:
      return t("Could not confirm the local servers. Return to this computer and refresh the list.");
  }
}

export function LocalEngines() {
  const server = useCurrentServer();
  const host = window.__CHAUSAR__;
  const online = useStatus().state === "online";
  const invoke = (window.__TAURI__ as { core?: { invoke?: Invoke } } | undefined)?.core?.invoke;
  const local =
    online &&
    !!invoke &&
    host?.platform === "desktop" &&
    host.url === server.url &&
    host.token === server.token &&
    !window.__CHAUSAR_TRAY_WINDOW__ &&
    new URLSearchParams(window.location.search).get("compact") !== "1";
  const me = useOp("people.me", {}, { enabled: local, topics: ["devices", "workspaces"] });
  if (!local || me.error || me.data?.host_owner !== true) return null;
  return <Panel key={server.id} invoke={invoke} address={server.url} token={server.token} />;
}

function Panel({ invoke, address, token }: { invoke: Invoke; address: string; token: string }) {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [busy, setBusy] = useState<Request>();
  const [error, setError] = useState<string>();
  const active = useRef(false);
  const session = useRef<() => boolean>(() => false);
  const send = useCallback(
    async (request: Request) => {
      const here = session.current;
      if (active.current || !here()) return;
      active.current = true;
      setBusy(request);
      setError(undefined);
      try {
        if (request.action === "restart" || request.action === "stop") {
          const yes = await confirm({
            title:
              request.action === "stop"
                ? t("Stop local server {n}?", { n: request.id })
                : t("Restart local server {n}?", { n: request.id }),
            about: t(
              "Save your work first. This closes the server window and interrupts work in progress. Saved data stays on this computer.",
            ),
            action: request.action === "stop" ? t("Stop") : t("Restart"),
          });
          if (!yes || !here()) return;
        }
        const next = await invoke("local_engines", { address, token, request });
        if (!Array.isArray(next?.rows)) throw new Error();
        if (here()) setSnapshot(next);
      } catch (e) {
        if (here()) {
          setError(problem(e));
          setSnapshot(undefined);
        }
      } finally {
        if (here()) {
          active.current = false;
          setBusy(undefined);
        }
      }
    },
    [address, token, invoke],
  );

  useEffect(() => {
    let open = true;
    session.current = () => open;
    active.current = false;
    const refresh = () => {
      if (open) void send({ action: "list" });
    };
    queueMicrotask(refresh);
    window.addEventListener("focus", refresh);
    return () => {
      open = false;
      window.removeEventListener("focus", refresh);
    };
  }, [send]);

  function control(title: string, request: Request) {
    const pending =
      busy?.action === request.action && (!("id" in request) || ("id" in busy && busy.id === request.id));
    return (
      <Button size="sm" busy={pending} disabled={!!busy} onClick={() => void send(request)}>
        {title}
      </Button>
    );
  }
  return (
    <div className="mb-10">
      <Section title={t("Extra local servers")}>
        <p className="mt-2 text-sm text-fg2">
          {t(
            "Each server has its own data and accepts connections only on this computer. Extra servers stop when you quit Chausar.",
          )}
        </p>
        <div className="mt-3 flex flex-wrap gap-2">
          {snapshot &&
            snapshot.rows.length < snapshot.limit &&
            control(t("Create and start a server"), { action: "create" })}
          {control(t("Refresh list"), { action: "list" })}
        </div>
        {error && (
          <p className="mt-2 text-sm text-fail" role="alert">
            {error}
          </p>
        )}
        {snapshot && (
          <>
            <p role="status" className="my-2 text-sm text-mute">
              {t("{count} of {limit} local servers created", {
                count: snapshot.rows.length,
                limit: snapshot.limit,
              })}
            </p>
            {snapshot.rows.map(({ id, run, occupied }) => (
              <div
                key={id}
                role="group"
                aria-label={t("Local server {n}", { n: id })}
                className="flex flex-wrap items-center justify-between gap-2 border-t border-line py-3"
              >
                <div>
                  <p className="font-medium">{t("Local server {n}", { n: id })}</p>
                  <p className="text-sm text-mute" role="status">
                    {occupied
                      ? t("This server folder is in use or unavailable. Check it before refreshing.")
                      : run === null
                        ? t("Stopped")
                        : t("Running")}
                  </p>
                </div>
                <div className="flex flex-wrap gap-2">
                  {occupied ? null : run === null ? (
                    control(t("Start"), { action: "start", id })
                  ) : (
                    <>
                      {control(t("Open as member"), { action: "open", id, run })}
                      {control(t("Restart"), { action: "restart", id, run })}
                      {control(t("Stop"), { action: "stop", id, run })}
                    </>
                  )}
                </div>
              </div>
            ))}
            {snapshot.rows.some((row) => row.run !== null) && (
              <p className="text-sm text-fg2">
                {t(
                  "Review the one-time invitation in a private window to join the first workspace as a member. Save your work before closing it.",
                )}
              </p>
            )}
          </>
        )}
      </Section>
    </div>
  );
}

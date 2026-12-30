import { useCallback, useEffect, useRef, useState } from "react";
import { useCurrentServer, useOp, useStatus } from "@/engine";
import { language, t, tn } from "@/i18n";
import { Button, Input, Section, confirm, full } from "@/kit";

type Request =
  | { action: "list" }
  | { action: "create"; name?: string }
  | { action: "start" | "check" | "archive" | "unarchive"; id: number }
  | { action: "restore"; id: number; ticket: string }
  | { action: "open"; id: number; run: number; workspace: string }
  | { action: "business"; id: number; run: number; name: string; language: string }
  | { action: "rooms" | "backup" | "stop" | "restart"; id: number; run: number };
type Room = { id: string; name: string; business: boolean };
type Row = {
  id: number;
  run: number | null;
  occupied: boolean;
  unavailable: boolean;
  name: string;
  archived: boolean;
  backup: { at: number; files: number } | null;
  opened: string | null;
  rooms: Room[] | null;
};
type Report = { id: number; result: "healthy" | "damaged" | "pending"; ticket: string | null };
type Snapshot = { rows: Row[]; limit: number; report: Report | null };
type Invoke = (
  command: "local_engines",
  args: { address: string; token: string; request: Request },
) => Promise<Snapshot>;

function problem(error: unknown) {
  switch (error) {
    case "name":
      return t("Use a name of up to 60 characters on one line.");
    case "duplicate":
      return t("That name is already in use here. Choose a different name.");
    case "rooms":
    case "business":
      return t("Could not confirm the businesses. Check the list before adding one again.");
    case "close":
      return t("Close this server’s private window first, then refresh the list.");
    case "backup":
      return t("Could not confirm the backup. Check free space and try again.");
    case "restore":
      return t("Restore failed. Check the database again and keep the original folder for recovery.");
    case "verify":
      return t(
        "The backup was copied but the database check failed. Leave this server stopped and check again.",
      );
    case "damaged":
      return t(
        "This server stayed stopped to protect your data. Check the database to review recovery options.",
      );
    case "missing":
      return t("Some server files are missing or unreadable. Put the original files back and try again.");
    case "busy":
      return t("A local server is changing. Wait a moment and refresh the list.");
    case "changed":
      return t("The server changed. Refresh the list before choosing again.");
    case "pages":
      return t("Opening a server needs the desktop app with its web pages installed.");
    case "open":
      return t("Could not open the private window. Close it if it is still open and try again.");
    case "engine":
      return t("The local server program is missing. Reinstall Chausar, then try again.");
    case "start":
      return t("Could not start this server. Check the database or try starting it again.");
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
  const [name, setName] = useState("");
  const [message, setMessage] = useState<string>();
  const [busy, setBusy] = useState<Request>();
  const [error, setError] = useState<string>();
  const active = useRef(false);
  const session = useRef<() => boolean>(() => false);
  const send = useCallback(
    async (request: Request, row?: Row) => {
      const here = session.current;
      if (active.current || !here()) return;
      active.current = true;
      setBusy(request);
      setError(undefined);
      setMessage(undefined);
      try {
        if (request.action === "restart" || request.action === "stop") {
          if (!row || row.id !== request.id) return;
          const server = serverName(row);
          const yes = await confirm({
            title:
              request.action === "stop"
                ? t("Stop {server}?", { server })
                : t("Restart {server}?", { server }),
            about: t(
              "Save your work first. This closes the server window and interrupts work in progress. Saved data stays on this computer.",
            ),
            action: request.action === "stop" ? t("Stop") : t("Restart"),
          });
          if (!yes || !here()) return;
        }
        if (request.action === "archive" || request.action === "restore") {
          if (!row || row.id !== request.id || (request.action === "restore" && !row.backup)) return;
          const server = serverName(row);
          const yes = await confirm(
            request.action === "archive"
              ? {
                  title: t("Put away {server}?", { server }),
                  about: t("Its businesses, files and backups stay here. You can bring it back at any time."),
                  action: t("Put away"),
                }
              : {
                  title: t("Restore {server} from {date}?", { server, date: full(row.backup!.at) }),
                  about: t(
                    "This replaces all businesses and files on this server. Newer work is kept separately. You may need to sign in again. The server stays stopped.",
                  ),
                  action: t("Restore backup"),
                  danger: true,
                },
          );
          if (!yes || !here()) return;
        }
        const next = await invoke("local_engines", { address, token, request });
        if (!Array.isArray(next?.rows)) throw new Error();
        if (!here()) return;
        setSnapshot(next);
        if (request.action === "create") setName("");
        if (request.action === "restore")
          setMessage(t("Backup restored and checked. Start the server when you’re ready."));
        if (request.action === "backup")
          setMessage(t("Backup saved and checked. Stop this server to review a restore."));
      } catch (e) {
        if (here()) {
          setError(problem(e));
          if (e === "duplicate" || e === "name") return;
          setSnapshot(undefined);
          if (request.action !== "list" && e !== "local") {
            try {
              const current = await invoke("local_engines", { address, token, request: { action: "list" } });
              if (here() && Array.isArray(current?.rows)) setSnapshot(current);
            } catch {
              /* Keep the original error and the manual refresh control. */
            }
          }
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

  function control(title: string, request: Request, row?: Row, disabled = false) {
    const pending =
      busy?.action === request.action &&
      (!("id" in request) || ("id" in busy && busy.id === request.id)) &&
      (request.action !== "open" || (busy.action === "open" && request.workspace === busy.workspace));
    return (
      <Button size="sm" busy={pending} disabled={!!busy || disabled} onClick={() => void send(request, row)}>
        {title}
      </Button>
    );
  }
  return (
    <div className="mb-10">
      <Section title={t("Extra local servers")}>
        <p className="mt-2 text-sm text-fg2">
          {t(
            "Each server has its own folder and accepts connections only on this computer. A business is a workspace inside a server. Extra servers stop when you quit Chausar.",
          )}
        </p>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          {snapshot && snapshot.rows.length < snapshot.limit && (
            <>
              <Input
                className="max-w-60"
                aria-label={t("Server name (optional)")}
                placeholder={t("Server name (optional)")}
                maxLength={60}
                value={name}
                disabled={!!busy}
                onInput={(e) => setName(e.currentTarget.value)}
              />
              {control(
                t("Create and start a server"),
                name.trim() ? { action: "create", name: name.trim() } : { action: "create" },
              )}
            </>
          )}
          {control(t("Refresh list"), { action: "list" })}
        </div>
        {error && (
          <p className="mt-2 text-sm text-fail" role="alert">
            {error}
          </p>
        )}
        {message && (
          <p className="mt-2 text-sm" role="status">
            {message}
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
            {snapshot.rows.map((row) => (
              <Server
                key={row.id}
                row={row}
                busy={!!busy}
                control={control}
                report={snapshot.report?.id === row.id ? snapshot.report : null}
              />
            ))}
          </>
        )}
      </Section>
    </div>
  );
}

function serverName(row: Row) {
  const number = t("Local server {n}", { n: row.id });
  return row.name ? t("{name} ({number})", { name: row.name, number }) : number;
}

type Control = (title: string, request: Request, row?: Row, disabled?: boolean) => React.ReactNode;

function Server({
  row,
  report,
  busy,
  control,
}: {
  row: Row;
  report: Report | null;
  busy: boolean;
  control: Control;
}) {
  const { id, run, unavailable, occupied, archived, backup, opened, rooms } = row;
  const title = serverName(row);
  const status = unavailable
    ? t("The original folder is missing or changed. Put it back and refresh the list.")
    : occupied
      ? t("This server folder is in use or unavailable. Check it before refreshing.")
      : archived
        ? t("Server put away")
        : run === null
          ? t("Stopped")
          : t("Running");
  return (
    <div role="group" aria-label={title} className="space-y-2 border-t border-line py-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">
          <p className="break-words font-medium">
            <bdi>{title}</bdi>
          </p>
          <p className="text-sm text-mute" role="status">
            {status}
          </p>
        </div>
        {!occupied && !unavailable && (
          <div className="flex flex-wrap gap-2">
            {archived ? (
              control(t("Bring back"), { action: "unarchive", id })
            ) : run === null ? (
              <>
                {control(t("Start server"), { action: "start", id })}
                {control(t("Check database"), { action: "check", id })}
                {control(t("Put away"), { action: "archive", id }, row)}
              </>
            ) : (
              <>
                {opened ? (
                  control(t("Return to window"), { action: "open", workspace: opened, id, run })
                ) : (
                  <>
                    {control(t("Workspaces"), { action: "rooms", id, run })}
                    {control(t("Back up now"), { action: "backup", id, run })}
                  </>
                )}
                {control(t("Restart"), { action: "restart", id, run }, row)}
                {control(t("Stop"), { action: "stop", id, run }, row)}
              </>
            )}
          </div>
        )}
      </div>
      {!unavailable && !occupied && (
        <>
          {backup && (
            <p className="text-sm text-fg2">
              {t("Last backup made here on {date} · {files}", {
                date: full(backup.at),
                files: tn(backup.files, "1 file", "{n} files"),
              })}
            </p>
          )}
          {opened && (
            <p className="text-sm text-fg2">
              {t("Close the private window to end its access. The server keeps running.")}
            </p>
          )}
          {rooms && run !== null && (
            <Workspaces
              key={`${run}:${rooms.length}`}
              id={id}
              run={run}
              rooms={rooms}
              busy={busy}
              control={control}
            />
          )}
          {report && (
            <div role="status" className="space-y-2 text-sm">
              <p>
                {report.result === "healthy"
                  ? t("The database passed the check. You can start this server.")
                  : report.result === "damaged"
                    ? t("The database is damaged. Keep the original folder and review your backup.")
                    : t(
                        "Some changes are pending. Try starting this server to finish them, then check again.",
                      )}
              </p>
              {report.ticket !== null && backup
                ? control(t("Restore backup"), { action: "restore", id, ticket: report.ticket }, row)
                : report.result !== "pending" && (
                    <p>
                      {t(
                        "No usable backup made here. Keep the original files. You can make a backup while the server is running.",
                      )}
                    </p>
                  )}
            </div>
          )}
        </>
      )}
    </div>
  );
}

function Workspaces({
  id,
  run,
  rooms,
  control,
  busy,
}: {
  id: number;
  run: number;
  rooms: Room[];
  busy: boolean;
  control: Control;
}) {
  const [name, setName] = useState("");
  return (
    <div className="space-y-2 text-sm">
      <p className="text-fg2">
        {t(
          "Open one workspace as a member. Review the invitation in a private window and save your work before closing it.",
        )}
      </p>
      {rooms.map((room) => (
        <div key={room.id} className="flex flex-wrap items-center justify-between gap-2">
          <span className="break-words">
            <bdi>{room.name}</bdi> · {room.business ? t("Business") : t("Personal")}
          </span>
          {control(t("Open as member"), { action: "open", id, run, workspace: room.id })}
        </div>
      ))}
      {!rooms.some((room) => room.business) && <p>{t("No businesses here yet. Add one below.")}</p>}
      <div className="flex flex-wrap items-center gap-2">
        <Input
          className="max-w-60"
          aria-label={t("Business name")}
          placeholder={t("Business name")}
          disabled={busy}
          value={name}
          maxLength={60}
          onInput={(e) => setName(e.currentTarget.value)}
        />
        {control(
          t("Add business"),
          { action: "business", id, run, name: name.trim(), language: language() },
          undefined,
          !name.trim(),
        )}
      </div>
    </div>
  );
}

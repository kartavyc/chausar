import { Download, PanelRightOpen } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Pairing } from "@/contracts";
import { asError, useAction, useCall, useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, CopyButton, Dialog, ErrorNote, Switch, toastError } from "@/kit";
import { useOwner } from "@/shell/role";

export function ChromePanel() {
  const [open, set] = useState(false);
  const available = useHasAll([
    "browser.chrome_panel",
    "devices.chrome_access",
    "devices.set_chrome_access",
    "devices.pair_start",
    "devices.pair_cancel",
    "devices.pairings",
  ]);
  const owner = useOwner();
  const server = useCurrentServer();
  const ws = useWorkspace();
  const url = new URL(server.url);
  const local = ["localhost", "127.0.0.1"].includes(url.hostname) && url.protocol === "http:";
  const access = useOp("devices.chrome_access", {}, { enabled: available && !!owner && local });
  const change = useAction("devices.set_chrome_access");
  if (!available || !owner || !local || !access.data) return null;
  const { enabled, revision } = access.data;
  return (
    <>
      <Button icon={PanelRightOpen} onClick={() => set(true)}>
        {t("Chrome panel")}
      </Button>
      {open && (
        <Dialog
          open
          title={t("Chrome panel")}
          onOpenChange={set}
          actions={<Button onClick={() => set(false)}>{t("Close")}</Button>}
        >
          <div className="space-y-4 text-sm">
            <Switch
              checked={enabled}
              disabled={change.isPending}
              onChange={(value) =>
                change.mutate({ enabled: value, revision }, { onSettled: () => void access.refetch() })
              }
              label={t("Allow access to signed-in Chrome on this computer")}
              hint={t(
                "Only the Chrome panel you pair can connect. You still choose the tab and review page text before sharing.",
              )}
            />
            <p>
              {t(
                "Turning this off disconnects all Chrome panels and cancels their unused codes across workspaces. Your sign-ins and separate browser profiles stay unchanged.",
              )}
            </p>
            <Install />
            {enabled && <Pair key={server.id + ws.id + revision} port={url.port || "80"} grant={revision} />}
          </div>
        </Dialog>
      )}
    </>
  );
}

function Install() {
  const call = useCall();
  const [busy, wait] = useState(false);
  const [problem, fail] = useState<unknown>();
  const alive = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  async function download() {
    wait(true);
    fail(undefined);
    try {
      const content = await call("browser.chrome_panel", {});
      if (!alive.current) return;
      const data = Uint8Array.from(atob(content), (c) => c.charCodeAt(0));
      const a = document.createElement("a");
      const url = URL.createObjectURL(new Blob([data], { type: "application/zip" }));
      a.href = url;
      a.download = "Chausar-Chrome.zip";
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 30000);
    } catch (e) {
      fail(e);
    } finally {
      wait(false);
    }
  }
  return (
    <div className="space-y-2 rounded-xl border border-line p-4">
      <h3 className="font-medium">{t("Install or update the Chrome panel")}</h3>
      <p className="text-fg2">
        {t(
          "Unzip the download. In Chrome, open chrome://extensions, enable Developer mode and choose Load unpacked. Select the unzipped folder. Replace any older copy of the panel.",
        )}
      </p>
      <Button disabled={busy} onClick={() => void download()} icon={Download}>
        {t("Download Chrome panel")}
      </Button>
      {!!problem && <ErrorNote error={asError(problem)} />}
    </div>
  );
}

function Pair({ port, grant }: { port: string; grant: string }) {
  const ws = useWorkspace();
  const call = useCall();
  const [pair, setPair] = useState<Pairing>();
  const [ended, finish] = useState(false);
  const [connected, confirm] = useState(false);
  const [problem, fail] = useState<unknown>();
  const [busy, wait] = useState(false);
  const current = useRef<Pairing | undefined>(undefined);
  const alive = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      const stale = current.current;
      if (stale) void call("devices.pair_cancel", { id: stale.id }).catch((e) => toastError(asError(e)));
    };
  }, [call]);
  useEffect(() => {
    if (!pair) return;
    let gone = false;
    let checking = false;
    const timer = setInterval(async () => {
      if (checking) return;
      checking = true;
      try {
        const pending = await call("devices.pairings", {});
        if (!gone && !pending.some((p) => p.id === pair.id)) {
          const devices = await call("devices.list", {});
          if (gone) return;
          confirm(
            devices.some((d) => d.pairing_id === pair.id && !d.revoked_at && d.platform === "Chrome panel"),
          );
          current.current = undefined;
          setPair(undefined);
          finish(true);
        }
      } catch (e) {
        if (!gone) fail(e);
      } finally {
        checking = false;
      }
    }, 2000);
    return () => {
      gone = true;
      clearInterval(timer);
    };
  }, [pair, call]);
  async function issue() {
    wait(true);
    fail(undefined);
    finish(false);
    try {
      const code = await call("devices.pair_start", {
        role: "member",
        chrome_grant: grant,
        workspaces: [ws.id],
        name: "Chrome · " + ws.name.slice(0, 50),
        minutes: 5,
      });
      if (!alive.current) {
        await call("devices.pair_cancel", { id: code.id });
        return;
      }
      current.current = code;
      setPair(code);
    } catch (e) {
      fail(e);
    } finally {
      wait(false);
    }
  }
  return (
    <div className="space-y-2">
      <h3 className="font-medium">{t("Connect to {name}", { name: ws.name })}</h3>
      <p className="text-fg2">
        {t(
          "Chrome gets member access to this workspace, including its chats. You can revoke access in Phones and computers.",
        )}
      </p>
      {connected ? (
        <p role="status" className="rounded-xl border border-line p-3">
          {t("Chrome is connected to {name}. Open a web page and click Chausar to start.", {
            name: ws.name,
          })}
        </p>
      ) : pair ? (
        <div className="space-y-2 rounded-xl bg-surface2 p-3">
          <p>
            {t(
              "Open Chausar in Chrome’s extensions and enter this code within five minutes. Closing this window cancels unused codes.",
            )}
          </p>
          <div className="flex items-center gap-3">
            <code className="text-lg tracking-widest">{pair.code}</code>
            <CopyButton text={pair.code} label={t("Copy the code")} />
          </div>
          <p>{t("Local port {port}", { port })}</p>
        </div>
      ) : (
        <>
          {ended && (
            <p role="status">
              {t("This code has been used, cancelled or expired. Check Chrome before creating another.")}
            </p>
          )}
          <Button kind="primary" disabled={busy} onClick={() => void issue()}>
            {t("Create a Chrome code")}
          </Button>
        </>
      )}
      {!!problem && <ErrorNote error={asError(problem)} />}
    </div>
  );
}

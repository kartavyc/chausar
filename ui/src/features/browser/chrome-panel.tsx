import { Download, PanelRightOpen } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Pairing } from "@/contracts";
import { asError, useCall, useCurrentServer, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, CopyButton, Dialog, ErrorNote, toastError } from "@/kit";
import { useOwner } from "@/shell/role";

export function ChromePanel() {
  const [open, set] = useState(false);
  const available = useHasAll([
    "browser.chrome_panel",
    "devices.pair_start",
    "devices.pair_cancel",
    "devices.pairings",
  ]);
  const owner = useOwner();
  const server = useCurrentServer();
  const ws = useWorkspace();
  if (!available || !owner) return null;
  const url = new URL(server.url);
  if (!["localhost", "127.0.0.1"].includes(url.hostname) || url.protocol !== "http:") return null;
  return (
    <>
      <Button icon={PanelRightOpen} onClick={() => set(true)}>
        {t("Chrome panel")}
      </Button>
      {open && <Setup key={server.id + ws.id} port={url.port || "80"} close={() => set(false)} />}
    </>
  );
}

function Setup({ port, close }: { port: string; close: () => void }) {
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
      if (stale) void call("devices.pair_cancel", { id: stale.id }).catch(() => {});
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
  async function done() {
    if (current.current) {
      try {
        await call("devices.pair_cancel", { id: current.current.id });
        current.current = undefined;
      } catch (e) {
        toastError(asError(e));
      }
    }
    close();
  }
  return (
    <Dialog
      open
      title={t("Chrome panel")}
      onOpenChange={(o) => {
        if (!o) void done();
      }}
      actions={<Button onClick={() => void done()}>{t("Close")}</Button>}
    >
      <div className="space-y-4 text-sm">
        <p>
          {t(
            "Chat beside a web page. Review the selected words or page text before sharing. Your browser sign-ins stay in Chrome.",
          )}
        </p>
        <div className="space-y-2 rounded-xl border border-line p-4">
          <h3 className="font-medium">{t("Install once in Chrome")}</h3>
          <p className="text-fg2">
            {t(
              "Unzip the download. In Chrome, open chrome://extensions, enable Developer mode and choose Load unpacked. Select the unzipped folder.",
            )}
          </p>
          <Button disabled={busy} onClick={() => void download()} icon={Download}>
            {t("Download Chrome panel")}
          </Button>
        </div>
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
        </div>
        {!!problem && <ErrorNote error={asError(problem)} />}
      </div>
    </Dialog>
  );
}

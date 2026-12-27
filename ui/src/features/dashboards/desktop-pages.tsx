import { useCallback, useEffect, useState } from "react";
import { AppWindow } from "lucide-react";
import { useCurrentServer, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { Button, Dialog, IconButton, Waiting } from "@/kit";
import type { Dashboard, Page } from "@/contracts";

type Call = <T>(command: string, args: { request: unknown }) => Promise<T>;
type Copy = { id: string; title: string; current: boolean };

function native() {
  return (window.__TAURI__ as { core?: { invoke?: Call } } | undefined)?.core?.invoke;
}

export function DesktopPages({ dashboard, page }: { dashboard: Dashboard; page: Page }) {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const owner = window.__CHAUSAR__;
  const local = Boolean(
    owner?.platform === "desktop" &&
    URL.canParse(owner.url) &&
    new URL(owner.url).origin === server.url &&
    owner.token === server.token,
  );
  const [supported, setSupported] = useState(false);
  const [show, setShow] = useState(false);
  useEffect(() => {
    if (!local) return;
    let here = true;
    const invoke = native();
    if (invoke) {
      void invoke<boolean>("desktop_page_manage", { request: { kind: "supported" } }).then(
        (ready) => here && setSupported(ready),
        () => here && setSupported(false),
      );
    }
    return () => {
      here = false;
    };
  }, [local]);
  if (!local || !supported || !page.id) return null;
  return (
    <>
      <IconButton icon={AppWindow} label={t("Desktop page launchers")} onClick={() => setShow(true)} />
      {show && (
        <Launchers
          key={JSON.stringify([workspace, dashboard.id, page.id, dashboard.version])}
          workspace={workspace}
          target={{ id: dashboard.id, page: page.id, version: dashboard.version }}
          title={page.title}
          close={() => setShow(false)}
        />
      )}
    </>
  );
}

type Target = { id: string; page: string; version: number };
type Change = { kind: "install"; hindi: boolean } | { kind: "open" | "revoke"; id: string };

function Launchers({
  workspace,
  target,
  title,
  close,
}: {
  workspace: string;
  target: Target;
  title: string;
  close: () => void;
}) {
  const [copies, setCopies] = useState<Copy[]>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [picked, pick] = useState<Copy>();
  const { id, page, version } = target;
  const request = useCallback(
    <T,>(fields: { kind: "list" } | Change) =>
      native()!<T>("desktop_page_manage", {
        request: { workspace, target: { id, page, version }, ...fields },
      }),
    [workspace, id, page, version],
  );

  useEffect(() => {
    let here = true;
    void request<Copy[]>({ kind: "list" }).then(
      (items) => here && setCopies(items),
      () => here && setError(t("Desktop launchers could not be listed.")),
    );
    return () => {
      here = false;
    };
  }, [request]);

  const change = async (input: Change) => {
    setBusy(true);
    setError("");
    setNote("");
    try {
      const result = await request<{ removed?: boolean } | null>(input);
      if (input.kind === "open") {
        close();
        return;
      }
      pick(undefined);
      if (result?.removed === false)
        setNote(t("Access was revoked. Remove the leftover shortcut from this computer."));
      setCopies(await request<Copy[]>({ kind: "list" }));
    } catch {
      setError(
        t("The launcher could not be changed. Check that this page is still available and try again."),
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Desktop page launchers")}
      about={t(
        "Install a shortcut for “{title}” on this computer. Each shortcut opens only this version of the page.",
        { title },
      )}
      actions={
        picked ? (
          <>
            <Button onClick={() => pick(undefined)} disabled={busy}>
              {t("Cancel")}
            </Button>
            <Button kind="primary" busy={busy} onClick={() => void change({ kind: "revoke", id: picked.id })}>
              {t("Revoke launcher")}
            </Button>
          </>
        ) : (
          <>
            <Button onClick={close} disabled={busy}>
              {t("Close")}
            </Button>
            <Button
              kind="primary"
              busy={busy}
              disabled={!copies}
              onClick={() => void change({ kind: "install", hindi: language() === "hi" })}
            >
              {t("Install desktop launcher")}
            </Button>
          </>
        )
      }
    >
      {error && (
        <p role="alert" className="text-danger">
          {error}
        </p>
      )}
      {note && (
        <p role="status" className="text-fg2">
          {note}
        </p>
      )}
      {picked ? (
        <p>
          {t("Revoke access for “{title}”?", {
            title: picked.title,
          })}
        </p>
      ) : !copies && !error ? (
        <Waiting />
      ) : (
        <ul className="divide-y divide-line">
          {copies?.map((copy) => (
            <li key={copy.id} className="flex flex-wrap items-center gap-2 py-2">
              <div className="min-w-0 flex-1 wrap-anywhere">
                {copy.title}
                {!copy.current && <p className="text-sm text-mute">{t("Page access changed")}</p>}
              </div>
              <Button
                disabled={busy || !copy.current}
                onClick={() => void change({ kind: "open", id: copy.id })}
              >
                {t("Open launcher")}
              </Button>
              <Button disabled={busy} onClick={() => pick(copy)}>
                {t("Revoke")}
              </Button>
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

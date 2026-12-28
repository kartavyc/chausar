import { useCallback, useEffect, useState } from "react";
import { AppWindow } from "lucide-react";
import { useCurrentServer, useEvents, useOp } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { language, t } from "@/i18n";
import { Button, Dialog, IconButton, Waiting } from "@/kit";

type Call = <T>(command: string, args: { request: unknown }) => Promise<T>;
type Copy = { id: string; title: string; workspace: string; current: boolean };
type Target = { id: string; page: string; version: number };
type Selection = { target: Target; title: string };
type Change = { kind: "install"; hindi: boolean } | { kind: "open" | "revoke"; id: string };

function native() {
  return (window.__TAURI__ as { core?: { invoke?: Call } } | undefined)?.core?.invoke;
}

export function DesktopPages({
  workspace,
  selection,
  labeled,
}: {
  workspace?: string;
  selection?: Selection;
  labeled?: boolean;
}) {
  const server = useCurrentServer();
  const owner = window.__CHAUSAR__;
  const local = Boolean(
    owner?.platform === "desktop" &&
    URL.canParse(owner.url) &&
    new URL(owner.url).origin === server.url &&
    owner.token === server.token,
  );
  const [supported, setSupported] = useState(false);
  const [show, setShow] = useState(false);
  useEvents((event) => {
    if (event.topic === "account") setShow(false);
  });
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
  if (!local || !supported) return null;
  return (
    <>
      {labeled ? (
        <Button icon={AppWindow} onClick={() => setShow(true)}>
          {t("Desktop page launchers")}
        </Button>
      ) : (
        <IconButton icon={AppWindow} label={t("Desktop page launchers")} onClick={() => setShow(true)} />
      )}
      {show && (
        <Launchers
          key={JSON.stringify([workspace, selection])}
          workspace={workspace}
          selection={selection}
          close={() => setShow(false)}
        />
      )}
    </>
  );
}

function Launchers({
  workspace,
  selection,
  close,
}: {
  workspace?: string;
  selection?: Selection;
  close: () => void;
}) {
  const workspaces = useOp("workspaces.list", {}, { enabled: !workspace }).data;
  const [copies, setCopies] = useState<Copy[]>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [picked, pick] = useState<Copy>();
  const { id, page, version } = selection?.target ?? {};
  const audience = useOp(
    "dashboards.page_question",
    { id: id ?? "", page: page ?? "", version: version ?? 0 },
    {
      enabled: !!selection,
      topics: ["agents", "conversations", "account"],
    },
  );
  const review = !audience.error && audience.data;
  const request = useCallback(
    <T,>(fields: { kind: "list" } | Change) =>
      native()!<T>("desktop_page_manage", {
        request: { workspace, ...(id === undefined ? {} : { target: { id, page, version } }), ...fields },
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
      if (input.kind === "revoke") {
        if (result?.removed === false)
          setNote(t("Access was revoked. Check the remaining shortcut on this computer."));
        setCopies((items) => items?.filter((copy) => copy.id !== input.id));
        return;
      }
      setCopies(await request<Copy[]>({ kind: "list" }));
    } catch {
      setError(
        input.kind === "revoke"
          ? t("The launcher could not be revoked. Try again.")
          : t("The launcher could not be changed. Check that this page is still available and try again."),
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
      about={
        selection
          ? t(
              "Install a shortcut for “{title}” on this computer. Each shortcut opens only this version of the page.",
              { title: selection.title },
            )
          : !workspace
            ? t("Manage launchers installed by this account across workspaces on this computer.")
            : undefined
      }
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
            {selection && (
              <Button
                kind="primary"
                busy={busy}
                disabled={!copies || audience.isFetching}
                onClick={() => void change({ kind: "install", hindi: language() === "hi" })}
              >
                {t("Install desktop launcher")}
              </Button>
            )}
          </>
        )
      }
    >
      {selection && !picked && review && review.conversation_id && (
        <p className="text-sm text-fg2 wrap-anywhere">
          {review.group
            ? t(
                "If you allow questions, {agent} will use the group chat “{chat}”. Everyone there may see your question and the reply.",
                { agent: review.agent, chat: review.chat ?? "" },
              )
            : t("If you allow questions, {agent} will use the private chat “{chat}” and reply there.", {
                agent: review.agent,
                chat: review.chat ?? "",
              })}
        </p>
      )}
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
      ) : copies?.length === 0 ? (
        <p className="text-fg2">{t("No desktop launchers to manage.")}</p>
      ) : (
        <ul className="divide-y divide-line">
          {copies?.map((copy) => {
            const space = workspaces?.find((w) => w.id === copy.workspace);
            return (
              <li key={copy.id} className="flex flex-wrap items-center gap-2 py-2">
                <div className="min-w-0 flex-1 wrap-anywhere">
                  {copy.title}
                  {space && (
                    <p className="text-sm text-fg2">
                      {space.state === "archived"
                        ? t("{workspace} (archived)", { workspace: workspaceName(space, workspaces) })
                        : workspaceName(space, workspaces)}
                    </p>
                  )}
                  {!copy.current && <p className="text-sm text-mute">{t("Page access changed")}</p>}
                </div>
                {selection && (
                  <Button
                    disabled={busy || !copy.current}
                    onClick={() => void change({ kind: "open", id: copy.id })}
                  >
                    {t("Open launcher")}
                  </Button>
                )}
                <Button disabled={busy} onClick={() => pick(copy)}>
                  {t("Revoke")}
                </Button>
              </li>
            );
          })}
        </ul>
      )}
    </Dialog>
  );
}

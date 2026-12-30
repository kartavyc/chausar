import { useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useState } from "react";
import { AppWindow } from "lucide-react";
import { useCurrentServer, useEngine, useEvents, useOp } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { language, t } from "@/i18n";
import { Button, Dialog, IconButton, Waiting } from "@/kit";
import { DesktopUpgrade, type LauncherChoices, type LauncherReview } from "./desktop-upgrade";

type Call = <T>(command: string, args: { request: unknown }) => Promise<T>;
type Copy = { id: string; title: string; workspace: string; current: boolean };
type Target = { id: string; page: string; version: number };
type Selection = { target: Target; title: string };
type Change =
  | { kind: "review"; copy: Copy }
  | { kind: "update"; id: string; choices: LauncherChoices }
  | { kind: "install"; hindi: boolean }
  | { kind: "open" | "revoke"; id: string };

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

type Permission = { launcher: string; version: number; current: boolean; ask: boolean; notify: boolean };

function CopyDetails({ copy }: { copy: Copy }) {
  const [expanded, setExpanded] = useState(false);
  return (
    <details onToggle={(event) => setExpanded(event.currentTarget.open)}>
      <summary className="cursor-pointer text-sm text-fg2">{t("Saved permissions")}</summary>
      {expanded && <CopyAccess copy={copy} />}
    </details>
  );
}

function CopyAccess({ copy }: { copy: Copy }) {
  const engine = useEngine();
  const input = { targets: [], launchers: [copy.id] };
  const query = useQuery({
    queryKey: ["dashboards.desktop_launcher_access", copy.workspace, input],
    queryFn: async ({ signal }) => {
      const result = await engine.call("dashboards.desktop_launcher_access", input, {
        workspace: copy.workspace,
        signal,
      });
      return (
        (result as { permissions?: Permission[] }).permissions?.find((row) => row.launcher === copy.id) ??
        null
      );
    },
    meta: { topics: ["account", "dashboards", "workspaces", "holds"] },
    retry: false,
    gcTime: 0,
    refetchOnMount: "always",
    refetchInterval: 10_000,
  });
  if (query.isPending) return <Waiting rows={1} />;
  if (query.error || !query.data)
    return (
      <p className="text-sm text-fg2">
        {t("Saved permissions are unavailable. You can still revoke this launcher.")}
      </p>
    );
  const grant = query.data;
  return (
    <div className="space-y-1 text-sm text-fg2">
      <p>{t("Version {n}", { n: grant.version })}</p>
      {!grant.current && <p>{t("Page access changed")}</p>}
      <p>{grant.ask ? t("AI questions allowed") : t("AI questions not allowed")}</p>
      <p>{grant.notify ? t("Answer notifications allowed") : t("Answer notifications not allowed")}</p>
    </div>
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
  const [upgrade, setUpgrade] = useState<{ copy: Copy; review: LauncherReview }>();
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
    <T,>(fields: { kind: "list" } | { kind: "review"; id: string } | Exclude<Change, { kind: "review" }>) =>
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
      if (input.kind === "review") {
        const review = await request<LauncherReview>({ kind: "review", id: input.copy.id });
        if (!review?.seen) throw Error();
        setUpgrade({ copy: input.copy, review });
        return;
      }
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
      if (input.kind === "update") {
        setUpgrade(undefined);
        setNote(t("Launcher updated. Reopen it to use your choices."));
      }
      try {
        setCopies(await request<Copy[]>({ kind: "list" }));
      } catch {
        setCopies(undefined);
        setError(t("Desktop launchers could not be listed."));
      }
    } catch {
      setUpgrade(undefined);
      if (input.kind === "update" || input.kind === "review") {
        setError(t("Check the latest page and permissions, then review the launcher again."));
        return;
      }
      setError(
        input.kind === "revoke"
          ? t("The launcher could not be revoked. Try again.")
          : t("The launcher could not be changed. Check that this page is still available and try again."),
      );
    } finally {
      setBusy(false);
    }
  };

  if (upgrade && selection) {
    return (
      <DesktopUpgrade
        copy={upgrade.copy.title}
        review={upgrade.review}
        version={selection.target.version}
        busy={busy}
        cancel={() => setUpgrade(undefined)}
        save={(choices) => void change({ kind: "update", id: upgrade.copy.id, choices })}
      />
    );
  }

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
      {!selection && !picked && !!copies?.length && (
        <p className="text-sm text-fg2">
          {t(
            "To change a shortcut’s permissions, open its page in Dashboards and choose Desktop page launchers.",
          )}
        </p>
      )}
      {selection && !picked && (
        <p className="text-sm text-fg2">
          {t(
            "A new launcher starts without AI questions or answer notifications. You can allow each separately when you open it.",
          )}
        </p>
      )}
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
        <div className="space-y-3 wrap-anywhere">
          <p>{t("Revoke access for “{title}”?", { title: picked.title })}</p>
          <CopyAccess copy={picked} />
          <p>
            {t(
              "This closes only this launcher and removes its permissions. The page and other launchers stay available.",
            )}
          </p>
        </div>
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
                <div className="min-w-0 flex-[1_1_12rem] wrap-anywhere">
                  {copy.title}
                  {space && (
                    <p className="text-sm text-fg2">
                      {space.state === "archived"
                        ? t("{workspace} (archived)", { workspace: workspaceName(space, workspaces) })
                        : workspaceName(space, workspaces)}
                    </p>
                  )}
                  {!copy.current && <p className="text-sm text-mute">{t("Page access changed")}</p>}
                  <CopyDetails copy={copy} />
                </div>
                {selection && (
                  <Button disabled={busy} onClick={() => void change({ kind: "review", copy })}>
                    {copy.current ? t("Review access") : t("Review update")}
                  </Button>
                )}
                {selection && copy.current && (
                  <Button disabled={busy} onClick={() => void change({ kind: "open", id: copy.id })}>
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

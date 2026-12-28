import { useMutation, useQuery } from "@tanstack/react-query";
import { FolderLock, FolderOpen } from "lucide-react";
import { type RefObject, useLayoutEffect, useRef, useState } from "react";
import type { Agent, ChannelFolderReview, ChannelFolders, SetChannelFolders } from "@/contracts";
import {
  type EngineError,
  asError,
  useCurrentServer,
  useEngine,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
} from "@/engine";
import { agentName } from "@/features/agents/names";
import { language, t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Input, Waiting } from "@/kit";
import {
  folderLimit,
  mayReviewFolders,
  pathProblem,
  readFolders,
  reviewFolders,
  sameList,
  visiblePath,
  writeFolders,
} from "./folders";
import { folderPicker, isDesktopHost } from "./picker";
import { FolderPath, FolderReviewDialog } from "./review";

export function ChannelFolderControl({ id }: { id: string }) {
  const operations = useOperations();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const status = useStatus();
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const eligible = status.state === "online" && !me.error && mayReviewFolders(operations.data, me.data);
  if (!eligible) return null;
  return <FolderButton key={JSON.stringify([server.url, workspace, id])} id={id} />;
}

function FolderButton({ id }: { id: string }) {
  const engine = useEngine();
  const [openOn, setOpenOn] = useState<typeof engine | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  return (
    <>
      <IconButton
        ref={trigger}
        icon={FolderLock}
        label={t("Channel folders")}
        onClick={() => setOpenOn(engine)}
      />
      {openOn === engine && <FolderDialog id={id} close={() => setOpenOn(null)} returnTo={trigger} />}
    </>
  );
}

type Snapshot = ChannelFolders & { agentIds: string[]; agents: Agent[]; open: boolean; rosterEvent: number };

function FolderDialog({
  id,
  close,
  returnTo,
}: {
  id: string;
  close: () => void;
  returnTo: RefObject<HTMLButtonElement | null>;
}) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const [version, resetDraft] = useState(0);
  const [rosterEvent, setRosterEvent] = useState(0);
  const latestRosterEvent = useRef(0);
  const savingNow = useRef(false);
  useLayoutEffect(
    () =>
      engine.onEvent((event) => {
        if (event.workspace_id !== workspace || event.topic !== "conversations" || event.entity_id !== id)
          return;
        const { data } = event;
        if (
          data &&
          typeof data === "object" &&
          "audience_changed" in data &&
          data.audience_changed === true
        ) {
          // Revoke the displayed review even if checking the folders on disk is slow.
          latestRosterEvent.current = event.seq;
          setRosterEvent(event.seq);
        }
      }),
    [engine, id, workspace],
  );
  const current = useQuery<Snapshot, EngineError>({
    queryKey: [readFolders, workspace, id],
    meta: { topics: ["conversations", "agents", "devices", "workspaces"] },
    refetchOnMount: "always",
    gcTime: 0,
    queryFn: async ({ signal }) => {
      const options = { workspace, signal, repeatable: true };
      const rosterEvent = latestRosterEvent.current;
      try {
        // The reviewed revision must be at least as old as the roster shown beside it.
        const folders = await engine.call(readFolders, { id }, options);
        const [chat, agents] = await Promise.all([
          engine.call("conversations.get", { id }, options),
          engine.call("agents.list", { include_archived: true }, options),
        ]);
        return { ...folders, agentIds: chat.agent_ids, agents, open: chat.state === "open", rosterEvent };
      } catch (error) {
        throw asError(error);
      }
    },
  });
  const save = useMutation<ChannelFolders, EngineError, SetChannelFolders>({
    mutationKey: [writeFolders],
    networkMode: "always",
    gcTime: 0,
    mutationFn: async (input) => {
      try {
        return await engine.call(writeFolders, input, { workspace });
      } catch (error) {
        throw asError(error);
      }
    },
  });
  const dismiss = () => {
    if (!savingNow.current) close();
  };
  const commit = (input: SetChannelFolders) => {
    if (
      savingNow.current ||
      engine.status.state !== "online" ||
      current.data?.rosterEvent !== latestRosterEvent.current
    )
      return;
    savingNow.current = true;
    save.mutate(input, {
      onSuccess: close,
      onError: (error) => {
        if (error.code === "conflict") void current.refetch({ cancelRefetch: false });
      },
      onSettled: () => {
        savingNow.current = false;
      },
    });
  };
  const refresh = async () => {
    const result = await current.refetch({ cancelRefetch: false });
    if (result.isSuccess && result.data.rosterEvent === latestRosterEvent.current) return result.data;
  };
  const reload = async () => {
    if (await refresh()) {
      save.reset();
      resetDraft((number) => number + 1);
    }
  };

  return (
    <Dialog
      open
      title={t("Channel folders")}
      about={t(
        "Choose up to 8 folders on this computer for agents to read in this channel and its discussions.",
      )}
      onOpenChange={(open) => !open && dismiss()}
      returnTo={returnTo}
      actions={!current.data && <Button onClick={dismiss}>{t("Cancel")}</Button>}
    >
      {current.data && current.isFetchedAfterMount ? (
        <FolderEditor
          key={version}
          id={id}
          current={current.data}
          rosterEvent={rosterEvent}
          fetching={current.isFetching}
          readError={current.error}
          saveError={save.error}
          saving={save.isPending}
          retry={() => void current.refetch()}
          refresh={refresh}
          reload={() => void reload()}
          close={dismiss}
          savingNow={savingNow}
          edit={save.reset}
          save={commit}
        />
      ) : current.error ? (
        <ErrorNote error={current.error} onRetry={() => void current.refetch()} />
      ) : (
        <Waiting />
      )}
    </Dialog>
  );
}

function FolderEditor({
  id,
  current,
  rosterEvent,
  fetching,
  readError,
  saveError,
  saving,
  retry,
  refresh,
  reload,
  close,
  savingNow,
  edit,
  save,
}: {
  id: string;
  current: Snapshot;
  rosterEvent: number;
  fetching: boolean;
  readError: EngineError | null;
  saveError: EngineError | null;
  saving: boolean;
  retry: () => void;
  refresh: () => Promise<Snapshot | undefined>;
  reload: () => void;
  close: () => void;
  savingNow: RefObject<boolean>;
  edit: () => void;
  save: (input: SetChannelFolders) => void;
}) {
  const server = useCurrentServer();
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const pick = folderPicker(server, workspace);
  const [original] = useState(() => ({
    revision: current.revision,
    agentIds: current.agentIds,
    rosterEvent: current.rosterEvent,
    paths: current.folders.map(({ path }) => path),
  }));
  const [paths, setPaths] = useState(original.paths);
  const [path, setPath] = useState("");
  const [problem, setProblem] = useState("");
  const [picking, setPicking] = useState(false);
  const [checking, setChecking] = useState(false);
  const [review, setReview] = useState<ChannelFolderReview | null>(null);
  const [reviewError, setReviewError] = useState<EngineError | null>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const reviewButton = useRef<HTMLButtonElement>(null);
  const pickerRun = useRef<AbortController | null>(null);
  const reviewRun = useRef<AbortController | null>(null);
  const authorizedReview = useRef<ChannelFolderReview | null>(null);
  useLayoutEffect(
    () => () => {
      pickerRun.current?.abort();
      reviewRun.current?.abort();
      authorizedReview.current = null;
    },
    [],
  );

  const changedSince = (snapshot: Snapshot) =>
    snapshot.revision !== original.revision ||
    snapshot.rosterEvent !== original.rosterEvent ||
    !sameList(original.agentIds, snapshot.agentIds);
  const stale = original.rosterEvent !== rosterEvent || changedSince(current);
  const unavailable = new Set(
    current.folders.filter((folder) => folder.available === false).map(({ path }) => path),
  );
  const blocked = paths.some((path) => unavailable.has(path));
  const invalidated = stale || !current.open || Boolean(readError) || blocked;
  const canEdit = !stale && current.open && !readError && !saving && !picking;
  const canReview = canEdit && !fetching && !path && !blocked && !sameList(original.paths, paths);
  const verified = invalidated || saveError ? null : review;
  if (invalidated && checking) setChecking(false);
  if ((invalidated || saveError) && review) setReview(null);
  useLayoutEffect(() => {
    if (!invalidated) return;
    reviewRun.current?.abort();
    reviewRun.current = null;
    authorizedReview.current = null;
  }, [invalidated]);

  const room = paths.length < folderLimit;
  const removed = verified
    ? original.paths.filter((path) => !verified.folders.some((folder) => folder.path === path))
    : [];
  const discardReview = () => {
    reviewRun.current?.abort();
    reviewRun.current = null;
    authorizedReview.current = null;
    setChecking(false);
    setReview(null);
    setReviewError(null);
  };
  const changeDraft = () => {
    discardReview();
    edit();
  };
  const add = (selected: string) => {
    switch (pathProblem(selected, paths)) {
      case "absolute":
        setProblem(t("Enter a full folder path."));
        return;
      case "duplicate":
        setProblem(t("This folder is already in the list."));
        return;
      case "limit":
        return;
    }
    changeDraft();
    setPaths([...paths, selected]);
    setPath("");
    setProblem("");
  };
  const choose = async () => {
    if (!pick || !canEdit || !room || pickerRun.current) return;
    discardReview();
    const request = new AbortController();
    pickerRun.current = request;
    setPicking(true);
    setProblem("");
    try {
      const chosen = await pick(language() === "hi");
      if (
        typeof chosen === "string" &&
        !request.signal.aborted &&
        engine.status.state === "online" &&
        isDesktopHost(server, window.__CHAUSAR__)
      )
        add(chosen);
    } catch (error) {
      if (!request.signal.aborted)
        setProblem(
          error === "busy"
            ? t("Finish other computer control or file selection first.")
            : t("Could not open the folder picker. Try again or enter the full path."),
        );
    } finally {
      if (!request.signal.aborted) {
        pickerRun.current = null;
        setPicking(false);
      }
    }
  };
  const beginReview = async () => {
    if (!canReview || reviewRun.current || authorizedReview.current || pickerRun.current || savingNow.current)
      return;
    const request = new AbortController();
    reviewRun.current = request;
    setChecking(true);
    setReviewError(null);
    edit();
    try {
      const latest = await refresh();
      if (
        request.signal.aborted ||
        !latest?.open ||
        changedSince(latest) ||
        latest.folders.some((folder) => !folder.available && paths.includes(folder.path))
      ) {
        return;
      }
      const result = await engine.call(
        reviewFolders,
        { id, revision: original.revision, paths },
        { workspace, signal: request.signal },
      );
      if (!request.signal.aborted && engine.status.state === "online") {
        authorizedReview.current = result;
        setReview(result);
      }
    } catch (error) {
      if (!request.signal.aborted) {
        const problem = asError(error);
        setReviewError(problem);
        if (problem.code === "conflict") void refresh();
      }
    } finally {
      if (reviewRun.current === request) {
        reviewRun.current = null;
        setChecking(false);
      }
    }
  };
  const dismissReview = () => {
    if (!savingNow.current) discardReview();
  };
  const saveReview = () => {
    if (!canReview || !verified || authorizedReview.current !== verified) return;
    authorizedReview.current = null;
    save({
      id,
      revision: original.revision,
      paths: verified.folders.map(({ path }) => path),
      review: verified.review,
    });
  };
  const actionError = saveError ?? reviewError;

  const notice = (
    <>
      {stale && (
        <div className="space-y-2">
          <p role="alert">
            {t("The folders or team changed. Reload to review the current folders and agents.")}
          </p>
          <p className="text-sm text-fg2">{t("Reloading discards your unsaved folder changes.")}</p>
          <Button disabled={fetching || saving} onClick={reload}>
            {t("Reload folders")}
          </Button>
        </div>
      )}
      {readError && <ErrorNote error={readError} onRetry={retry} />}
      {actionError && !stale && (
        <div className="space-y-1">
          <ErrorNote error={actionError} />
          <p className="text-sm text-fg2">
            {t("If a folder is unavailable, remove it from the list and review again.")}
          </p>
        </div>
      )}
    </>
  );

  return (
    <div className="space-y-4">
      {paths.length ? (
        <ul aria-label={t("Selected folders")} className="space-y-1">
          {paths.map((folder) => (
            <li
              key={folder}
              className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line px-3 py-2 text-sm"
            >
              <span className="min-w-0 flex-1">
                <FolderPath path={folder} />
                {unavailable.has(folder) && <span className="block text-fail">{t("Unavailable")}</span>}
              </span>
              <Button
                size="sm"
                disabled={!canEdit}
                aria-label={t("Remove folder {path}", { path: visiblePath(folder) })}
                onClick={() => {
                  changeDraft();
                  setProblem("");
                  setPaths(paths.filter((other) => other !== folder));
                }}
              >
                {t("Remove")}
              </Button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("No channel folders selected.")}</p>
      )}

      {room ? (
        <form
          className="space-y-2"
          onSubmit={(event) => {
            event.preventDefault();
            if (canEdit && path) add(path);
          }}
        >
          <Field label={t("Full folder path")}>
            <Input
              dir="ltr"
              value={path}
              disabled={!canEdit}
              spellCheck={false}
              autoComplete="off"
              onChange={(event) => {
                changeDraft();
                setPath(event.target.value);
                setProblem("");
              }}
            />
          </Field>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" size="sm" disabled={!canEdit || !path}>
              {t("Add folder")}
            </Button>
            {pick && (
              <Button
                size="sm"
                icon={FolderOpen}
                busy={picking}
                disabled={!canEdit && !picking}
                onClick={() => void choose()}
              >
                {t("Choose folder")}
              </Button>
            )}
          </div>
          {problem && (
            <p role="alert" className="text-sm text-fail">
              {problem}
            </p>
          )}
        </form>
      ) : (
        <p className="text-sm text-fg2">{t("This channel has reached the limit of 8 folders.")}</p>
      )}
      {blocked && <p className="text-sm text-fg2">{t("Remove unavailable folders before reviewing.")}</p>}
      {!verified && notice}
      <div className="flex flex-wrap justify-end gap-2">
        <Button ref={cancelButton} disabled={saving} onClick={close}>
          {t("Cancel")}
        </Button>
        <Button
          ref={reviewButton}
          kind="primary"
          busy={checking}
          disabled={!canReview && !checking}
          onClick={() => void beginReview()}
        >
          {t("Review folder access")}
        </Button>
      </div>
      {verified && (
        <FolderReviewDialog
          close={dismissReview}
          returnTo={canReview ? reviewButton : cancelButton}
          canSave={canReview}
          saving={saving}
          save={saveReview}
          folders={verified.folders}
          removed={removed}
          agents={current.agentIds.map((id) => ({
            id,
            name: agentName(
              current.agents.find((agent) => agent.id === id),
              { always: true },
            ),
          }))}
        />
      )}
    </div>
  );
}

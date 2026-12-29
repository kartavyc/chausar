import { useFavourites } from "./favourite-controls";
import { movedFolder, preferences } from "./favourites";
import { useMutation } from "@tanstack/react-query";
import { ArrowUp, Folder } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Entry } from "@/contracts";
import { asError, EngineError, useCall, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, List, Row, Waiting, toast } from "@/kit";
import { childOf, mayBrowse } from "./agent-scope";
import { movable, moveReview, moveTarget, parentOf, sameEntry, visitedFolder } from "./library";

export function MoveEntry({ entry, close }: { entry: Entry; close: () => void }) {
  const ws = useWorkspace();
  const saved = useFavourites();
  const call = useCall();
  const [trail, setTrail] = useState<Entry[]>([]);
  const current = trail.at(-1);
  const path = current?.path ?? "";
  const list = useOp("files.list", { path: path || null });
  const folders = (list.data ?? []).filter(
    (e) =>
      e.kind === "folder" &&
      childOf(e, path, ws.id) &&
      movable(e) &&
      (e.path === parentOf(entry.path) || moveTarget(entry, e.path)),
  );
  const to = moveTarget(entry, path);
  const conflict = list.data?.some((e) => e.path.normalize().toLowerCase() === to?.normalize().toLowerCase());
  const lifetime = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    const controller = new AbortController();
    lifetime.current = controller;
    return () => controller.abort();
  }, []);
  const move = useMutation({
    mutationFn: async () => {
      const { signal } = lifetime.current!;
      // Refresh access and the visible choices. The engine also checks the
      // original selection inside the move transaction.
      async function stillHere(item: Entry) {
        const parent = parentOf(item.path);
        const rows = await call("files.list", { path: parent || null }, signal);
        return rows.some((row) => childOf(row, parent, ws.id) && sameEntry(item, row));
      }
      if (
        !to ||
        !(await stillHere(entry)) ||
        (current && !(await stillHere(current))) ||
        !mayBrowse(await call("people.me", {}, signal), ws.id, "files.move") ||
        signal.aborted
      )
        throw new EngineError({
          code: "conflict",
          message: t("The file or its access changed. Return to the folder and check again."),
        });
      return call("files.move", { from: entry.path, to, review: moveReview(entry, current) });
    },
  });
  const pending = move.isPending;
  function navigate(next: Entry[]) {
    move.reset();
    setTrail(next);
  }
  return (
    <Dialog
      open
      title={t("Move to folder")}
      about={ws.name}
      onOpenChange={(o) => !o && !pending && close()}
      actions={
        <>
          <Button kind="ghost" disabled={pending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            disabled={!to || !!conflict || !list.isSuccess || list.isFetching}
            busy={pending}
            onClick={() =>
              move.mutate(undefined, {
                onSuccess: () => {
                  const from = visitedFolder(entry);
                  const parent = current ? visitedFolder(current) : "";
                  if (from && parent !== undefined)
                    saved?.set((value) => movedFolder(preferences(value), ws.id, from, parent));
                  close();
                  toast(t("Moved to {folder}", { folder: path || t("Files") }));
                },
              })
            }
          >
            {t("Move here")}
          </Button>
        </>
      }
    >
      <p className="wrap-anywhere">
        <bdi>{entry.path}</bdi> → <bdi>{to ?? (path || t("Files"))}</bdi>
      </p>
      <div className="mt-4 flex items-center gap-2 border-b border-line py-2">
        {current && (
          <IconButton
            icon={ArrowUp}
            label={t("Up one folder")}
            disabled={pending}
            onClick={() => navigate(trail.slice(0, -1))}
          />
        )}
        <bdi className="wrap-anywhere">{path || t("Files")}</bdi>
      </div>
      {list.error ? (
        <ErrorNote error={list.error} onRetry={() => void list.refetch()} />
      ) : list.isFetching ? (
        <Waiting />
      ) : (
        <List>
          {folders.map((e) => (
            <Row
              key={e.path}
              lead={<Folder size={16} aria-hidden />}
              title={<bdi>{e.name}</bdi>}
              onOpen={pending ? undefined : () => navigate([...trail, e])}
            />
          ))}
        </List>
      )}
      {!list.error && !list.isFetching && (
        <p className="mt-3 text-sm text-fg2">
          {!current && !folders.length && !to
            ? t("Create a folder in Files first, then move this item.")
            : !to
              ? t("Choose a different folder in this workspace.")
              : conflict
                ? t("This name is already in use here. Choose another folder.")
                : t("The file history moves with it.")}
        </p>
      )}
      {move.error && <ErrorNote error={asError(move.error)} />}
    </Dialog>
  );
}

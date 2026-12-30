import { ArrowLeft, FolderPlus, FolderUsers } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { SharedFolder, SharedFolderAccess, SharedFolderReview } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, List, Row, Segmented, Waiting, toast } from "@/kit";
import { accessRows, memberName, selectAccess } from "./shared-access";
import { SharedFiles } from "./shared-files";

const label = (v?: SharedFolderAccess) =>
  v === "write" ? t("Read and edit") : v === "read" ? t("Read only") : t("No access");

export function SharedFoldersButton({ initial }: { initial?: string }) {
  const [open, show] = useState(false);
  const ws = useWorkspace();
  if (
    !useHasAll(["files.shared_folders", "files.set_shared_folder", "files.list", "files.read", "files.write"])
  )
    return null;
  return (
    <>
      <Button size="sm" kind="ghost" icon={FolderUsers} onClick={() => show(true)}>
        {t("Shared folders")}
      </Button>
      {open && (
        <Dialog
          open
          width="lg"
          title={t("Shared folders")}
          onOpenChange={show}
          about={t("Only you and the agents you choose in {workspace} can open these folders.", {
            workspace: ws.name,
          })}
        >
          <Manager key={ws.id} initial={initial} />
        </Dialog>
      )}
    </>
  );
}

function Manager({ initial }: { initial?: string }) {
  const ws = useWorkspace().id;
  const query = useOp("files.shared_folders", {}, { topics: ["agents", "workspaces", "devices"] });
  const [path, choose] = useState(initial);
  const [edit, start] = useState<{ review: SharedFolderReview; folder?: SharedFolder }>();
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  const review = query.data;
  if (!review || review.workspace_id !== ws) return <Waiting />;
  const selected = review.folders.find((f) => f.path === path);
  if (edit)
    return (
      <Edit
        {...edit}
        stale={edit.review.revision !== review.revision}
        cancel={() => {
          start(undefined);
          void query.refetch();
        }}
        done={async (path) => {
          await query.refetch();
          choose(path);
          start(undefined);
        }}
      />
    );
  return (
    <div className="space-y-3">
      {selected ? (
        <>
          <div className="flex flex-wrap justify-between gap-2">
            <Button icon={ArrowLeft} size="sm" onClick={() => choose(undefined)}>
              {t("All shared folders")}
            </Button>
            <Button size="sm" onClick={() => start({ review, folder: selected })}>
              {t("Change access")}
            </Button>
          </div>
          <h3 className="font-medium wrap-anywhere">
            <bdi>{selected.name}</bdi>
          </h3>
          <Access review={review} grants={selected.grants} />
          <SharedFiles key={selected.path} folder={selected} upload />
        </>
      ) : (
        <>
          <Button icon={FolderPlus} onClick={() => start({ review })}>
            {t("New shared folder")}
          </Button>
          {review.folders.length ? (
            <List>
              {review.folders.map((f) => (
                <Row
                  key={f.path}
                  lead={<FolderUsers size={16} />}
                  title={<bdi>{f.name}</bdi>}
                  sub={<Access review={review} grants={f.grants} />}
                  onOpen={() => choose(f.path)}
                />
              ))}
            </List>
          ) : (
            <p className="text-sm text-fg2">
              {t("Create a folder for files such as price lists or orders.")}
            </p>
          )}
        </>
      )}
    </div>
  );
}

type Selection = { review: SharedFolderReview; folder?: SharedFolder };

export function Access({
  review,
  grants,
  before,
}: {
  review: SharedFolderReview;
  grants: SharedFolder["grants"];
  before?: SharedFolder["grants"];
}) {
  const rows = accessRows(review, grants, before);
  return (
    <div className="space-y-1 text-sm text-fg2 wrap-anywhere">
      {!Object.keys(grants).length && <p>{t("Only you")}</p>}
      {rows.map((r) => (
        <p key={r.id}>
          <bdi>{r.name}</bdi> {!r.active && t("(inactive)")} ·{" "}
          {before && r.before !== r.access && <>{label(r.before)} → </>}
          {label(r.access)}
        </p>
      ))}
    </div>
  );
}

function Edit({
  review,
  folder,
  cancel,
  done,
  stale,
}: Selection & { cancel: () => void; done: (path: string) => void; stale: boolean }) {
  const [name, rename] = useState(folder?.name ?? "");
  const [grants, change] = useState(folder?.grants ?? {});
  const [confirm, show] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    if (confirm) heading.current?.focus();
  }, [confirm]);
  const save = useAction("files.set_shared_folder", { quiet: true });
  const clean = name.trim().normalize();
  const invalid = !clean || /^[.~]|[\\/:]/.test(clean);
  const agents = review.agents.filter((a) => a.active || folder?.grants[a.id]);
  const changed = !folder || accessRows(review, grants, folder.grants).some((r) => r.before !== r.access);
  return (
    <div className="space-y-4">
      {stale ? (
        <p role="alert">{t("Folder access changed. Review it again.")}</p>
      ) : confirm ? (
        <>
          <h3 className="font-medium wrap-anywhere" tabIndex={-1} ref={heading}>
            {t("Review access for {name}", { name: clean })}
          </h3>
          <p className="text-sm">
            {t(
              "Access includes existing files, earlier versions and new files. Removing access keeps the files.",
            )}
          </p>
          <Access review={review} grants={grants} before={folder?.grants ?? {}} />
        </>
      ) : (
        <>
          {folder ? (
            <h3 className="font-medium wrap-anywhere">
              <bdi>{folder.name}</bdi>
            </h3>
          ) : (
            <Field
              label={t("Folder name")}
              error={clean && invalid ? t("Choose a different folder name.") : undefined}
            >
              <Input autoFocus value={name} onChange={(e) => rename(e.target.value)} />
            </Field>
          )}
          <p className="text-sm text-fg2">
            {t(
              "Choose who can read files or add and change them. Each agent’s usual tool permissions still apply.",
            )}
          </p>
          <List>
            {agents.map((a) => (
              <li key={a.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
                <span className="wrap-anywhere">
                  <bdi>{memberName(review, a.id)}</bdi> {!a.active && t("(inactive)")}
                </span>
                <Segmented<SharedFolderAccess | "none">
                  label={memberName(review, a.id)}
                  value={grants[a.id] ?? "none"}
                  onChange={(v) => change(selectAccess(grants, a.id, v))}
                  options={[
                    { value: "none", label: t("No access") },
                    {
                      value: "read",
                      label: t("Read only"),
                      disabled: !a.active && folder?.grants[a.id] !== "read",
                    },
                    {
                      value: "write",
                      label: t("Read and edit"),
                      disabled: !a.active && folder?.grants[a.id] !== "write",
                    },
                  ]}
                />
              </li>
            ))}
          </List>
          {folder && Object.keys(grants).length > 0 && (
            <Button size="sm" onClick={() => change({})}>
              {t("Remove all agent access")}
            </Button>
          )}
        </>
      )}
      {save.error && <ErrorNote error={save.error} />}
      <div className="flex flex-wrap justify-end gap-2">
        <Button
          disabled={save.isPending}
          onClick={() => {
            if (confirm && !stale) {
              show(false);
              save.reset();
            } else cancel();
          }}
        >
          {confirm && !stale ? t("Back") : t("Cancel")}
        </Button>
        {!stale &&
          (confirm ? (
            <Button
              kind="primary"
              busy={save.isPending}
              onClick={() => {
                save.mutate(
                  {
                    workspace_id: review.workspace_id,
                    revision: review.revision,
                    name: clean,
                    create: !folder,
                    grants,
                  },
                  {
                    onSuccess: (saved) => {
                      toast(t("Folder access saved"));
                      done(saved.folders.find((f) => f.name === clean)!.path);
                    },
                  },
                );
              }}
            >
              {folder ? t("Save access") : t("Create shared folder")}
            </Button>
          ) : (
            <Button kind="primary" disabled={invalid || !changed} onClick={() => show(true)}>
              {t("Review access")}
            </Button>
          ))}
      </div>
    </div>
  );
}

/**
 * Versions of every file in an app project. What a version would change is reviewed first, file by
 * file, and the restore only goes ahead while the project is still the one that was reviewed.
 */
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Eye, FolderClock, RotateCcw, Save, Undo2 } from "lucide-react";
import { useState } from "react";
import { asError, useEngine, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  List,
  Row,
  Section,
  Tag,
  Time,
  Waiting,
  bytes,
  confirm,
  toast,
} from "@/kit";
import { AppPreview } from "./preview";
import { appBlueprintPath, parseAppBlueprint } from "./model";
import { useMay } from "@/shell/role";
import { type FileChange, type FileRevision, appChangeError, projectCall } from "./operations";

const TOPICS = ["files", "file_snapshots", "runs", "conversations"];
/** Longer files are opened in Files. */
const SHOWN = 20_000;

const outcome = {
  added: () => t("Added since. Restoring moves it to the trash."),
  changed: () => t("Changed since. Restoring brings the earlier content back."),
  removed: () => t("Removed since. Restoring brings it back."),
} as const;

export function ProjectVersionsPanel({
  slug,
  generating = false,
  hasUnsavedChanges = false,
  quiet = false,
  onRestored,
}: {
  slug: string;
  generating?: boolean;
  hasUnsavedChanges?: boolean;
  /** Show nothing when there is no version to offer. */
  quiet?: boolean;
  onRestored: () => Promise<void>;
}) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const mayWrite = useMay("files.write");
  const [open, setOpen] = useState<string | null>(null);
  const [undo, setUndo] = useState<{ previous: string; current: string } | null>(null);
  const [working, setWorking] = useState<"save" | "restore" | "undo" | null>(null);
  const [notice, setNotice] = useState<{ message: string; recovery?: string | null } | null>(null);

  const list = useInfiniteQuery({
    queryKey: ["app_studio.versions", ws, slug],
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) =>
      projectCall(engine, ws, "app_studio.versions", { slug, before: pageParam }).catch((e) => {
        throw asError(e);
      }),
    getNextPageParam: (page) => (page.older ? page.items.at(-1)?.id : undefined),
    meta: { topics: TOPICS },
  });
  const state = list.data?.pages[0];
  const items = list.data?.pages.flatMap((page) => page.items) ?? [];

  async function save() {
    setWorking("save");
    setNotice(null);
    try {
      const { saved } = await projectCall(engine, ws, "app_studio.capture", { slug });
      toast(saved ? t("Saved every project file as one version") : t("This version is already saved"));
      await list.refetch();
    } catch (e) {
      setNotice(appChangeError(e));
    } finally {
      setWorking(null);
    }
  }

  async function restore(version: string, current: string, isUndo: boolean) {
    if (!mayWrite || working) return;
    const ok = await confirm({
      title: isUndo ? t("Undo this project restore?") : t("Restore every project file to this version?"),
      about: hasUnsavedChanges
        ? t("Unsaved edits in the editor will be cleared. Saved files stay in history or go to the trash.")
        : t("Files as they are now stay in history or go to the trash. Nothing is deleted for good."),
      action: isUndo ? t("Undo project restore") : t("Restore project"),
    });
    if (!ok) return;
    setWorking(isUndo ? "undo" : "restore");
    setNotice(null);
    try {
      const done = await projectCall(engine, ws, "app_studio.restore", {
        slug,
        version,
        current,
        undo: isUndo,
      });
      setOpen(null);
      toast(isUndo ? t("Undid the project restore") : t("Restored every project file as a new version"));
      const fresh = await list.refetch();
      const now = fresh.data?.pages[0];
      setUndo(!isUndo && now?.saved ? { previous: done.previous, current: now.current } : null);
      await onRestored();
    } catch (e) {
      setNotice(appChangeError(e));
      await list.refetch();
    } finally {
      setWorking(null);
    }
  }

  if (!state) {
    if (quiet) return null;
    return (
      <div className="p-4">
        {list.error ? (
          <ErrorNote error={appChangeError(list.error)} onRetry={() => void list.refetch()} />
        ) : (
          <Waiting rows={3} />
        )}
      </div>
    );
  }
  if (quiet && items.length === 0) return null;

  const blocked = state.busy
    ? t("Wait for the current app change or chat reply to finish.")
    : generating
      ? t("Wait for the current app change to finish.")
      : null;

  return (
    <div className="flex flex-col gap-4 p-4">
      {notice && <ErrorNote error={notice} />}

      {undo && undo.current === state.current && mayWrite && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line-strong bg-surface px-3 py-2.5 text-sm">
          <span>{t("The project as it was before the restore is still saved.")}</span>
          <Button
            size="sm"
            icon={Undo2}
            busy={working === "undo"}
            why={blocked}
            onClick={() => void restore(undo.previous, undo.current, true)}
          >
            {t("Undo project restore")}
          </Button>
        </div>
      )}

      <Section
        title={t("Project versions")}
        className="mb-0"
        aside={
          mayWrite &&
          !state.saved && (
            <Button
              size="sm"
              icon={Save}
              busy={working === "save"}
              why={state.too_many ? t("This project has more than 500 files.") : null}
              onClick={() => void save()}
            >
              {t("Save project version")}
            </Button>
          )
        }
      >
        <p className="mb-2 text-sm text-fg2">
          {t(
            "Every file in the project folder, saved around app changes and chat requests. The link to this chat stays as it is.",
          )}
        </p>
        {items.length === 0 ? (
          <Empty icon={FolderClock} title={t("No project versions yet")}>
            {t("One is saved with the next app change or chat request.")}
          </Empty>
        ) : (
          <List>
            {items.map((v, i) => (
              <Row
                key={v.id}
                title={
                  <span className="flex flex-wrap items-center gap-2">
                    <span>{t(v.label)}</span>
                    {i === 0 && state.saved && <Tag>{t("Project now")}</Tag>}
                  </span>
                }
                sub={`${tn(v.files, "1 file", "{n} files")} · ${bytes(v.bytes)}`}
                meta={<Time at={v.created_at} />}
                showActions
                actions={
                  !(i === 0 && state.saved) && (
                    <Button
                      size="sm"
                      kind="ghost"
                      icon={Eye}
                      aria-expanded={open === v.id}
                      onClick={() => setOpen(open === v.id ? null : v.id)}
                    >
                      {open === v.id ? t("Close review") : t("Review changes")}
                    </Button>
                  )
                }
                stack
              />
            ))}
          </List>
        )}
        {list.hasNextPage && (
          <Button
            className="mt-2"
            size="sm"
            kind="ghost"
            busy={list.isFetchingNextPage}
            onClick={() => void list.fetchNextPage()}
          >
            {t("Show older versions")}
          </Button>
        )}
      </Section>

      {open && (
        <Review
          key={open}
          slug={slug}
          version={open}
          busy={working === "restore"}
          blocked={blocked}
          onRestore={mayWrite ? (current) => void restore(open, current, false) : undefined}
        />
      )}
    </div>
  );
}

export function Review({
  slug,
  version,
  busy,
  blocked,
  onRestore,
}: {
  slug: string;
  version: string;
  busy: boolean;
  blocked: string | null;
  onRestore?: (current: string) => void;
}) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const [shown, setShown] = useState<string | null>(null);
  const compared = useQuery({
    queryKey: ["app_studio.compare", ws, slug, version],
    queryFn: () =>
      projectCall(engine, ws, "app_studio.compare", { slug, version }).catch((e) => {
        throw asError(e);
      }),
    meta: { topics: TOPICS },
  });
  const data = compared.data;
  if (!data) {
    return compared.error ? <ErrorNote error={appChangeError(compared.error)} /> : <Waiting rows={3} />;
  }
  const name = (path: string) => path.split("/").slice(2).join("/");
  return (
    <Section
      title={t("What restoring would change")}
      className="mb-0"
      aside={
        onRestore && (
          <Button
            size="sm"
            icon={RotateCcw}
            busy={busy}
            why={
              blocked ??
              (data.changes.length === 0
                ? t("The project already matches this version.")
                : data.app
                  ? null
                  : t("This version has no app file."))
            }
            onClick={() => onRestore(data.current)}
          >
            {t("Restore project")}
          </Button>
        )
      }
    >
      <p className="mb-2 text-sm text-fg2">
        {data.changes.length
          ? tn(data.changes.length, "1 file differs from now", "{n} files differ from now")
          : t("Nothing differs from now.")}
      </p>
      {data.app && <RevisionPreview key={data.app.sha256} slug={slug} revision={data.app} />}
      <List>
        {data.changes.map((change) => (
          <Row
            key={change.path}
            title={name(change.path)}
            sub={outcome[change.change]()}
            meta={<span className="nums">{bytes((change.then ?? change.now)?.size ?? 0)}</span>}
            showActions
            actions={
              <Button
                size="sm"
                kind="ghost"
                aria-expanded={shown === change.path}
                onClick={() => setShown(shown === change.path ? null : change.path)}
              >
                {shown === change.path ? t("Hide content") : t("Show content")}
              </Button>
            }
            stack
          />
        ))}
      </List>
      {data.changes
        .filter((change) => change.path === shown)
        .map((change) => (
          <SideBySide key={change.path} name={name(change.path)} change={change} />
        ))}
    </Section>
  );
}

function SideBySide({ name, change }: { name: string; change: FileChange }) {
  return (
    <div className="@container mt-3" role="group" aria-label={name}>
      <div className="grid gap-3 @xl:grid-cols-2">
        <Content title={t("In this version")} revision={change.then} />
        <Content title={t("Project now")} revision={change.now} />
      </div>
    </div>
  );
}

/** One exact revision, always as text. Project files are never opened as pages here. */
function Content({ title, revision }: { title: string; revision: FileRevision | null }) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const read = useQuery({
    queryKey: ["app_studio.file", ws, revision?.id, revision?.version, revision?.sha256],
    enabled: revision !== null && revision.size <= SHOWN,
    queryFn: async () => {
      const got = await engine.call(
        "files.read",
        { id: revision!.id, version: revision!.version },
        { workspace: ws },
      );
      // A plain null is a file that has no text to show.
      return got.file.sha256 === revision!.sha256 ? (got.text ?? null) : null;
    },
    meta: { topics: [] },
  });
  return (
    <div className="min-w-0">
      <h4 className="mb-1 text-xs font-medium text-fg2">{title}</h4>
      {revision === null ? (
        <p className="text-sm text-fg2">{t("Not in the project")}</p>
      ) : revision.size > SHOWN ? (
        <p className="text-sm text-fg2">{t("Too long to show here. Open it in Files.")}</p>
      ) : read.error ? (
        <ErrorNote error={appChangeError(read.error)} />
      ) : read.data === undefined ? (
        <Waiting rows={2} />
      ) : read.data === null ? (
        <p className="text-sm text-fg2">{t("No text to show for this file.")}</p>
      ) : (
        <pre
          tabIndex={0}
          aria-label={title}
          className="max-h-72 overflow-auto rounded-md border border-line bg-inner p-2 text-xs break-words whitespace-pre-wrap"
        >
          {read.data || t("(Empty)")}
        </pre>
      )}
    </div>
  );
}

function RevisionPreview({ slug, revision }: { slug: string; revision: FileRevision }) {
  const ws = useWorkspace().id;
  const engine = useEngine();
  const [open, setOpen] = useState(false);
  const read = useQuery({
    queryKey: ["app-studio", "review", ws, slug, revision.id, revision.version, revision.sha256],
    enabled: open,
    retry: false,
    queryFn: async () => {
      const { file, text } = await engine.call(
        "files.read",
        { id: revision.id, version: revision.version },
        { workspace: ws },
      );
      const parsed = parseAppBlueprint(text ?? "");
      if (
        !parsed.ok ||
        file.workspace_id !== ws ||
        file.id !== revision.id ||
        file.version !== revision.version ||
        file.sha256 !== revision.sha256 ||
        file.path !== appBlueprintPath(slug)
      ) {
        throw new Error(t("Version {n} could not be parsed as an app blueprint.", { n: revision.version }));
      }
      return parsed.blueprint;
    },
  });
  return (
    <div className="mb-3">
      <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? t("Close preview") : t("Try this project version")}
      </Button>
      {open &&
        (read.error ? (
          <ErrorNote error={appChangeError(read.error)} onRetry={() => void read.refetch()} />
        ) : read.data ? (
          <AppPreview
            blueprint={read.data}
            meta={{ runtime: "declarative" }}
            historicalVersion={revision.version}
          />
        ) : (
          <Waiting rows={2} />
        ))}
    </div>
  );
}

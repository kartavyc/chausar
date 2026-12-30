/**
 * Single App Studio project workspace: live safe preview, declarative editor, isolated project
 * conversation, version history with safe restore/undo, and bounded local interaction testing.
 */
import { useQuery } from "@tanstack/react-query";
import { RefreshCw, Save } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import type { File } from "@/contracts";
import { useEngine, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  Input,
  Page,
  Segmented,
  Tag,
  Waiting,
  confirm,
  cx,
  toast,
  toastError,
} from "@/kit";
import { useNarrow } from "@/shell/layout";
import { useMay, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import type { ScreenProps } from "@/shell/feature";
import { ProjectChat } from "./chat";
import { BlueprintEditor } from "./editor";
import {
  type AppBlueprint,
  type ProjectMeta,
  appBlueprintPath,
  isValidSlug,
  parseAppBlueprint,
  parseProjectMeta,
  projectMetaPath,
  serializeBlueprint,
  serializeProjectMeta,
} from "./model";
import { appChangeError, changeApp, projectCall } from "./operations";
import { AppPreview } from "./preview";
import { createProjectChat } from "./projects";
import { ProjectVersionsPanel } from "./project-versions";
import { checkRuntimeSupport } from "./runner";
import { SharePanel } from "./share-panel";
import { SavedTests } from "./tests-panel";
import { type HistoricalPreview, VersionsPanel } from "./versions";

type PaneTab = "preview" | "edit" | "chat" | "versions" | "tests" | "share";

type LoadedProject = {
  meta: ProjectMeta;
  metaFile: File;
  blueprint: AppBlueprint;
  savedText: string;
  appFile: File;
};

export default function AppStudioProjectScreen({ params }: ScreenProps) {
  const ws = useWorkspace().id;
  const slug = params.slug ?? "";
  if (!isValidSlug(slug)) {
    return (
      <Page title={t("App Studio")} up={{ to: "/app-studio", label: t("App Studio") }}>
        <Empty
          title={t("That app project address is not valid")}
          action={<Button onClick={() => go("/app-studio")}>{t("Back to App Studio")}</Button>}
        />
      </Page>
    );
  }
  return <ProjectWorkspace key={ws + "/" + slug} ws={ws} slug={slug} />;
}

function ProjectWorkspace({ ws, slug }: { ws: string; slug: string }) {
  const engine = useEngine();
  const narrow = useNarrow();
  const mayWrite = useMay("files.write");
  const mayCreateChat = useMay("conversations.create");
  const owner = useOwner();

  const [draftOverride, setDraftOverride] = useState<{ base: LoadedProject; blueprint: AppBlueprint } | null>(
    null,
  );
  const [raw, setRaw] = useState<string | null>(null);
  const [saveNote, setSaveNote] = useState("");
  const [linking, setLinking] = useState(false);
  const [saving, setSaving] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [conflict, setConflict] = useState<{ latestVersion: number } | null>(null);
  const [historical, setHistorical] = useState<HistoricalPreview | null>(null);
  const [tab, setTab] = useState<PaneTab>("edit");

  // Also observe sibling projects for quick switching.
  const siblings = useOp("files.list", { path: "App Studio" }, { topics: ["files"] });

  const projectQuery = useQuery<LoadedProject, Error>({
    queryKey: ["app-studio", "project", ws, slug],
    // Files may have changed while the project was closed.
    refetchOnMount: "always",
    queryFn: async () => {
      const metaRead = await engine.call("files.read", { path: projectMetaPath(slug) }, { workspace: ws });
      const parsedMeta = parseProjectMeta(metaRead.text ?? "");
      if (!parsedMeta.ok) throw new Error(parsedMeta.error);
      const meta = parsedMeta.meta;
      const metaFile = metaRead.file;
      // Checked before anything is written: a copied folder still names the project it came from.
      if (meta.slug !== slug) throw new Error(t("This folder holds a copy of another app project."));

      // An imported project may have no App Studio blueprint at all.
      const support = checkRuntimeSupport(meta);
      const appRead = await engine
        .call("files.read", { path: appBlueprintPath(slug) }, { workspace: ws })
        .catch((error: unknown) => {
          if (!support.supported && (error as { code?: string })?.code === "not_found")
            throw new Error(support.reason + " " + support.recovery);
          throw error;
        });
      const parsedApp = parseAppBlueprint(appRead.text ?? "");
      if (!parsedApp.ok)
        throw new Error(support.supported ? t(parsedApp.error) : support.reason + " " + support.recovery);

      return {
        meta,
        metaFile,
        blueprint: parsedApp.blueprint,
        savedText: serializeBlueprint(parsedApp.blueprint),
        appFile: appRead.file,
      };
    },
  });

  // Keep both file identities pinned to the first edit, including an incomplete JSON draft.
  const loaded = draftOverride?.base ?? projectQuery.data ?? null;
  const draft = draftOverride?.blueprint ?? loaded?.blueprint ?? null;
  const setDraft = (next: AppBlueprint) => {
    if (loaded) setDraftOverride({ base: loaded, blueprint: next });
  };

  const reloadProject = async () => {
    const fresh = await projectQuery.refetch();
    if (fresh.error) {
      toastError(appChangeError(fresh.error));
      return;
    }
    setDraftOverride(null);
    setRaw(null);
    setSaveNote("");
    setConflict(null);
    setHistorical(null);
  };

  const draftText = useMemo(() => (draft ? serializeBlueprint(draft) : ""), [draft]);
  const parsed = useMemo(() => parseAppBlueprint(raw ?? draftText), [raw, draftText]);
  const hasUnsavedChanges = Boolean(loaded && draft && (!parsed.ok || draftText !== loaded.savedText));
  useEffect(() => {
    if (!hasUnsavedChanges) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [hasUnsavedChanges]);

  async function saveChanges(forceAfterReload = false) {
    if (!loaded || !draft || !parsed.ok || !mayWrite || saving || generating) return;
    setSaving(true);
    try {
      let app = loaded.appFile;
      if (forceAfterReload) {
        const latest = await engine.call("files.read", { path: appBlueprintPath(slug) }, { workspace: ws });
        if (latest.file.id !== app.id) {
          toastError({ message: t("This app file was replaced. Reload the project before saving.") });
          return;
        }
        if (latest.file.version !== conflict?.latestVersion) {
          setConflict({ latestVersion: latest.file.version });
          return;
        }
        app = latest.file;
      }
      const written = await changeApp(engine, ws, slug, app, loaded.metaFile, {
        kind: "save",
        text: serializeBlueprint(draft),
        note: saveNote.trim() || t("Saved app edits"),
      });
      await reloadProject();
      toast(t("Saved version {n}", { n: written.version }));
    } catch (e) {
      const err = e as Error & { code?: string; get?: (k: string) => unknown; recovery?: string };
      if (err.code === "conflict") {
        const latest = Number(err.get?.("version") ?? loaded.appFile.version + 1);
        setConflict({ latestVersion: latest });
      } else {
        toastError(appChangeError(err));
      }
    } finally {
      setSaving(false);
    }
  }

  async function generateApp(request: string) {
    if (
      !loaded ||
      !mayWrite ||
      loaded.meta.runtime !== "declarative" ||
      hasUnsavedChanges ||
      saving ||
      generating
    ) {
      return false;
    }
    setGenerating(true);
    try {
      const written = await changeApp(engine, ws, slug, loaded.appFile, loaded.metaFile, {
        kind: "generate",
        request,
      });
      await reloadProject();
      toast(t("Saved version {n}", { n: written.version }));
      return true;
    } catch (e) {
      toastError(appChangeError(e));
      return false;
    } finally {
      setGenerating(false);
    }
  }

  /** Point the project at a new chat of its own. The old id is never opened or changed. */
  async function startNewChat() {
    if (!loaded || linking) return;
    setLinking(true);
    try {
      const conv = await createProjectChat(engine, ws, slug, loaded.meta.name);
      await engine.call(
        "files.write",
        {
          path: projectMetaPath(slug),
          text: serializeProjectMeta({ ...loaded.meta, conversationId: conv.id, updatedAt: Date.now() }),
          expect_id: loaded.metaFile.id,
          expect_version: loaded.metaFile.version,
          note: "Linked project conversation",
        },
        { workspace: ws },
      );
    } catch (e) {
      toastError(appChangeError(e));
    }
    await projectQuery.refetch();
    setLinking(false);
  }

  async function keepBeforeRequest() {
    // The engine also saves around each request. A project that cannot be saved can still be talked about.
    await projectCall(engine, ws, "app_studio.capture", { slug }).catch(() => undefined);
  }

  if (projectQuery.isPending && !loaded) {
    return (
      <Page title={t("App Studio")} up={{ to: "/app-studio", label: t("App Studio") }}>
        <Waiting rows={5} />
      </Page>
    );
  }

  if ((projectQuery.error && !draftOverride) || !loaded || !draft) {
    return (
      <Page title={t("App Studio")} up={{ to: "/app-studio", label: t("App Studio") }}>
        <ErrorNote
          error={{
            message: projectQuery.error?.message || t("Could not open this app project."),
            recovery: t("Return to App Studio and choose a project."),
          }}
          action={<Button onClick={() => go("/app-studio")}>{t("Back to App Studio")}</Button>}
        />
        {/* A file that no longer opens is exactly when an earlier version is wanted. */}
        <ProjectVersionsPanel slug={slug} quiet onRestored={reloadProject} />
      </Page>
    );
  }

  const activeTab: PaneTab = !narrow && tab === "preview" ? "edit" : tab;
  const shownBlueprint = historical ? historical.blueprint : draft;
  const shownVersion = historical ? historical.version : loaded.appFile.version;
  const shownSha = historical ? historical.sha256 : loaded.appFile.sha256;

  const projectFolders = (siblings.data ?? []).filter((e) => e.kind === "folder" && isValidSlug(e.name));

  return (
    <Page
      title={loaded.meta.name}
      width="full"
      flush
      up={{ to: "/app-studio", label: t("App Studio") }}
      actions={
        <div className="flex flex-wrap items-center gap-2">
          <Tag>{t("Version {n}", { n: loaded.appFile.version })}</Tag>
          {hasUnsavedChanges && <Tag>{t("Unsaved changes")}</Tag>}
          {mayWrite && loaded.meta.runtime === "declarative" && (
            <Button
              kind="primary"
              size="sm"
              icon={Save}
              busy={saving}
              disabled={!hasUnsavedChanges || !parsed.ok || generating || !!historical}
              onClick={() => void saveChanges(false)}
            >
              {t("Save version")}
            </Button>
          )}
        </div>
      }
      tools={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <Segmented
            label={t("Project view")}
            value={activeTab}
            onChange={setTab}
            options={[
              ...(narrow ? [{ value: "preview" as const, label: t("Preview") }] : []),
              { value: "edit", label: t("Edit") },
              { value: "chat", label: t("Chat") },
              { value: "versions", label: t("Versions") },
              { value: "tests", label: t("Tests") },
              { value: "share", label: t("Share app") },
            ]}
          />
          <div className="flex flex-wrap items-center gap-2">
            {mayWrite && loaded.meta.runtime === "declarative" && hasUnsavedChanges && (
              <Input
                className="w-52 narrow:w-full"
                value={saveNote}
                aria-label={t("Version note")}
                placeholder={t("Version note (optional)")}
                onChange={(e) => setSaveNote(e.target.value)}
              />
            )}
            {projectFolders.length > 1 && (
              <nav aria-label={t("Switch project")} className="flex flex-wrap items-center gap-1">
                {projectFolders.slice(0, 6).map((f) => (
                  <Button
                    key={f.name}
                    size="sm"
                    kind={f.name === slug ? "plain" : "ghost"}
                    onClick={async () => {
                      if (f.name === slug || saving || generating) return;
                      if (
                        hasUnsavedChanges &&
                        !(await confirm({
                          title: t("Discard unsaved edits?"),
                          about: t(
                            "Your last saved version stays in history. Unsaved edits in the editor will be cleared.",
                          ),
                          action: t("Discard edits"),
                        }))
                      )
                        return;
                      go(`/app-studio/${f.name}`);
                    }}
                  >
                    {f.name}
                  </Button>
                ))}
              </nav>
            )}
          </div>
        </div>
      }
    >
      <div className="flex h-full min-h-0 flex-col">
        {hasUnsavedChanges && !parsed.ok && (
          <p role="alert" className="border-b border-line px-4 py-2 text-sm text-fail">
            {raw === null
              ? t("Fix the draft before saving.") + " " + t(parsed.error)
              : t("Fix the draft before saving. The preview shows the last valid JSON.")}
          </p>
        )}
        {conflict && (
          <div
            role="alert"
            className="flex flex-wrap items-center justify-between gap-2 border-b border-line-strong bg-inner px-4 py-2.5 text-sm"
          >
            <div>
              <p className="font-medium">
                {t("This app changed elsewhere (now version {n}). Your edits were not overwritten.", {
                  n: conflict.latestVersion,
                })}
              </p>
              <p className="text-fg2">
                {t("Reload the latest version to inspect it, or save your draft as a new version on top.")}
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button size="sm" icon={RefreshCw} onClick={() => void reloadProject()}>
                {t("Reload latest")}
              </Button>
              <Button
                size="sm"
                busy={saving}
                disabled={!parsed.ok || generating}
                onClick={() => void saveChanges(true)}
              >
                {t("Save as new version")}
              </Button>
            </div>
          </div>
        )}

        <div className="flex min-h-0 flex-1 narrow:flex-col">
          <div
            className={cx(
              "min-h-0 min-w-0 flex-1 overflow-y-auto border-r border-line narrow:border-r-0",
              narrow && activeTab !== "preview" && "hidden",
            )}
          >
            <AppPreview
              key={JSON.stringify([
                loaded.appFile.id,
                historical?.version,
                historical?.sha256,
                loaded.appFile.sha256,
                loaded.appFile.version,
                shownBlueprint.initialState,
              ])}
              blueprint={shownBlueprint}
              meta={loaded.meta}
              historicalVersion={historical?.version ?? null}
              onExitHistorical={() => setHistorical(null)}
            />
          </div>

          <div
            className={cx(
              "min-h-0 min-w-0 flex-1 overflow-y-auto",
              narrow && activeTab === "preview" && "hidden",
            )}
          >
            {activeTab === "edit" && (
              <BlueprintEditor
                blueprint={draft}
                raw={raw}
                onRaw={setRaw}
                readOnly={!mayWrite || loaded.meta.runtime !== "declarative" || generating || saving}
                onChange={(next) => {
                  setHistorical(null);
                  setDraft(next);
                }}
              />
            )}

            {activeTab === "chat" &&
              (loaded.meta.conversationId ? (
                <ProjectChat
                  key={loaded.meta.conversationId}
                  conversationId={loaded.meta.conversationId}
                  slug={slug}
                  onStartNew={owner && mayWrite && mayCreateChat ? startNewChat : undefined}
                  projectName={loaded.meta.name}
                  generating={generating || saving}
                  hasUnsavedChanges={hasUnsavedChanges}
                  onBeforeSend={
                    mayWrite && loaded.meta.runtime === "declarative" ? keepBeforeRequest : undefined
                  }
                  onGenerate={mayWrite && loaded.meta.runtime === "declarative" ? generateApp : undefined}
                />
              ) : (
                <Empty
                  title={t("No conversation linked to this project")}
                  action={
                    owner &&
                    mayWrite &&
                    mayCreateChat && (
                      <Button busy={linking} onClick={() => void startNewChat()}>
                        {t("Start a new project chat")}
                      </Button>
                    )
                  }
                >
                  {t("Projects created in App Studio keep their own dedicated conversation.")}
                </Empty>
              ))}

            {activeTab === "versions" && (
              <>
                <VersionsPanel
                  app={loaded.appFile}
                  metadata={loaded.metaFile}
                  slug={slug}
                  canRestore={loaded.meta.runtime === "declarative"}
                  generating={generating || saving}
                  hasUnsavedChanges={hasUnsavedChanges}
                  previewingVersion={historical?.version ?? null}
                  onPreviewVersion={(v) => {
                    setHistorical(v);
                    if (v && narrow) setTab("preview");
                  }}
                  onRestored={async () => {
                    await reloadProject();
                  }}
                />
                {loaded.meta.runtime === "declarative" && (
                  <ProjectVersionsPanel
                    slug={slug}
                    generating={generating || saving}
                    hasUnsavedChanges={hasUnsavedChanges}
                    onRestored={reloadProject}
                  />
                )}
              </>
            )}

            {activeTab === "share" && (
              <SharePanel
                app={loaded.appFile}
                metadata={loaded.metaFile}
                blueprint={loaded.blueprint}
                blocked={
                  loaded.meta.runtime !== "declarative"
                    ? t("Only declarative mini apps can be shared as snapshots.")
                    : historical || hasUnsavedChanges || saving || generating
                      ? t("Return to the saved app and finish any edits before sharing.")
                      : null
                }
                reload={reloadProject}
              />
            )}

            {activeTab === "tests" &&
              (hasUnsavedChanges ? (
                <div className="space-y-2 p-4 text-sm text-fg2">
                  <p role="status">{t("Save your edits to test this version.")}</p>
                  <Button
                    size="sm"
                    onClick={() => {
                      setHistorical(null);
                      setTab("edit");
                    }}
                  >
                    {t("Edit")}
                  </Button>
                </div>
              ) : saving || generating ? (
                <p role="status" className="p-4">
                  {t("Wait for the current app change to finish.")}
                </p>
              ) : (
                <SavedTests
                  key={JSON.stringify([
                    loaded.appFile.id,
                    loaded.appFile.version,
                    loaded.appFile.sha256,
                    loaded.metaFile.id,
                    loaded.metaFile.version,
                    loaded.metaFile.sha256,
                    shownVersion,
                    shownSha,
                  ])}
                  app={loaded.appFile}
                  metadata={loaded.metaFile}
                  reload={reloadProject}
                  onExitHistorical={historical ? () => setHistorical(null) : undefined}
                  blueprint={historical?.blueprint ?? loaded.blueprint}
                  meta={loaded.meta}
                  build={{ slug, version: shownVersion, sha256: shownSha }}
                />
              ))}
          </div>
        </div>
      </div>
    </Page>
  );
}

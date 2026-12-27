/**
 * App Studio landing screen: list distinct app projects in the active workspace, create a new
 * project from a working starter mini app with its own conversation, and reopen existing ones.
 */
import { useQuery } from "@tanstack/react-query";
import { AppWindow, Plus } from "lucide-react";
import { useState } from "react";
import { useEngine, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Choices,
  Dialog,
  Empty,
  Field,
  Input,
  List,
  Page,
  Row,
  Tag,
  Time,
  Waiting,
  toast,
  toastError,
} from "@/kit";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import {
  APP_STUDIO_ROOT,
  PROJECT_SCHEMA_VERSION,
  type ProjectMeta,
  appBlueprintPath,
  isValidSlug,
  parseProjectMeta,
  projectMetaPath,
  sanitizeSlug,
  serializeBlueprint,
  serializeProjectMeta,
} from "./model";
import { STARTERS, starterById } from "./starters";

export default function AppStudioScreen() {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const mayWrite = useMay("files.write");
  const mayCreateChat = useMay("conversations.create");
  const canCreate = mayWrite && mayCreateChat;

  const entries = useOp("files.list", { path: APP_STUDIO_ROOT }, { topics: ["files"] });
  const [creating, setCreating] = useState(false);

  const folders = (entries.data ?? []).filter((e) => e.kind === "folder" && isValidSlug(e.name));
  const foldersKey = folders.map((e) => `${e.name}:${e.modified}`).join("|");

  const metaQuery = useQuery({
    queryKey: ["app-studio", "projects", ws, foldersKey],
    enabled: entries.data !== undefined,
    queryFn: async () => {
      const loaded: ProjectMeta[] = [];
      for (const folder of folders) {
        try {
          const read = await engine.call(
            "files.read",
            { path: projectMetaPath(folder.name) },
            { workspace: ws },
          );
          const parsed = parseProjectMeta(read.text ?? "");
          if (parsed.ok) loaded.push(parsed.meta);
        } catch {
          // Ignore folders that are not App Studio projects.
        }
      }
      loaded.sort((a, b) => b.updatedAt - a.updatedAt);
      return loaded;
    },
  });

  const projects = metaQuery.data ?? [];

  const newButton = canCreate ? (
    <Button kind="primary" icon={Plus} onClick={() => setCreating(true)}>
      {t("New app project")}
    </Button>
  ) : null;

  const waiting = (entries.isPending && !entries.error) || (metaQuery.isPending && projects.length === 0);

  return (
    <Page title={t("App Studio")} up={{ to: "/files", label: t("Files") }} actions={newButton}>
      <p className="mb-5 text-sm text-fg2">
        {t(
          "Build and test local declarative mini apps in this workspace. Each project keeps its own files, versions and conversation.",
        )}
      </p>

      {waiting ? (
        <Waiting rows={3} />
      ) : projects.length === 0 ? (
        <Empty icon={AppWindow} title={t("No app projects yet")} action={newButton}>
          {t(
            "Start from a working sample mini app, edit it locally and keep its chat and versions separate.",
          )}
        </Empty>
      ) : (
        <List>
          {projects.map((p) => (
            <Row
              key={p.slug}
              to={`/app-studio/${p.slug}`}
              lead={<AppWindow size={16} aria-hidden className="text-fg2" />}
              title={p.name}
              sub={p.description || starterById(p.starterId).summary}
              meta={
                <span className="flex flex-wrap items-center gap-2">
                  <Tag>{p.runtime === "declarative" ? t("Local app") : p.runtimeName || p.runtime}</Tag>
                  <Time at={p.updatedAt} />
                </span>
              }
              stack
            />
          ))}
        </List>
      )}

      {creating && (
        <CreateProjectDialog
          existingSlugs={new Set(projects.map((p) => p.slug))}
          onClose={() => setCreating(false)}
          onCreated={(slug) => {
            setCreating(false);
            go(`/app-studio/${slug}`);
          }}
        />
      )}
    </Page>
  );
}

function CreateProjectDialog({
  existingSlugs,
  onClose,
  onCreated,
}: {
  existingSlugs: Set<string>;
  onClose: () => void;
  onCreated: (slug: string) => void;
}) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [starterId, setStarterId] = useState(STARTERS[0]!.id);
  const [busy, setBusy] = useState(false);

  const slug = sanitizeSlug(name);
  const slugTaken = Boolean(slug && existingSlugs.has(slug));
  const reason = !name.trim()
    ? t("Enter a project name.")
    : !isValidSlug(slug)
      ? t("Use letters or numbers in the project name.")
      : slugTaken
        ? t("A project with this name already exists.")
        : null;

  async function create() {
    if (reason || busy) return;
    setBusy(true);
    try {
      const starter = starterById(starterId);
      const blueprint = starter.create(name.trim());
      const now = Date.now();
      const conv = await engine.call(
        "conversations.create",
        {
          title: `App Studio: ${name.trim()}`,
          kind: "direct",
          about: { type: "app_studio", id: slug },
        },
        { workspace: ws },
      );
      const meta: ProjectMeta = {
        schemaVersion: PROJECT_SCHEMA_VERSION,
        slug,
        name: name.trim(),
        description: description.trim() || starter.summary,
        starterId: starter.id,
        runtime: "declarative",
        conversationId: conv.id,
        createdAt: now,
        updatedAt: now,
      };
      await engine.call(
        "files.write",
        {
          path: appBlueprintPath(slug),
          text: serializeBlueprint(blueprint),
          expect_version: 0,
          note: `Starter: ${starter.name}`,
        },
        { workspace: ws },
      );
      await engine.call(
        "files.write",
        {
          path: projectMetaPath(slug),
          text: serializeProjectMeta(meta),
          expect_version: 0,
          note: "Created app project",
        },
        { workspace: ws },
      );
      toast(t("Created {name}", { name: meta.name }));
      onCreated(slug);
    } catch (e) {
      toastError(e as Error & { recovery?: string });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !busy && onClose()}
      title={t("New app project")}
      about={t("Starts with a working local mini app and its own conversation. No AI turn is required.")}
      actions={
        <>
          <Button disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" type="submit" form="new-app-project" busy={busy} why={reason}>
            {t("Create project")}
          </Button>
        </>
      }
    >
      <form
        id="new-app-project"
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <Field
          label={t("Project name")}
          hint={slug ? t("Saved in App Studio/{slug}", { slug }) : t("For example, Kaveri Counter")}
          error={name.trim() ? reason : undefined}
        >
          <Input autoFocus value={name} disabled={busy} onChange={(e) => setName(e.target.value)} required />
        </Field>
        <Field label={t("Short note")} optional>
          <Input
            value={description}
            disabled={busy}
            placeholder={t("What this mini app helps you do")}
            onChange={(e) => setDescription(e.target.value)}
          />
        </Field>
        <Choices
          label={t("Starter mini app")}
          value={starterId}
          onChange={setStarterId}
          options={STARTERS.map((s) => ({
            value: s.id,
            label: t(s.name),
            hint: t(s.summary),
          }))}
        />
      </form>
    </Dialog>
  );
}

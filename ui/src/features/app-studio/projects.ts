/**
 * Creating a starter project and tying it to its own chat. A half-made project can be finished by
 * trying again, and a folder that holds something else is never written over.
 */
import { type Conversation, type Engine, asError } from "@/engine";
import { t } from "@/i18n";
import {
  PROJECT_SCHEMA_VERSION,
  type ProjectMeta,
  appBlueprintPath,
  parseProjectMeta,
  projectMetaPath,
  serializeBlueprint,
  serializeProjectMeta,
} from "./model";
import type { StarterTemplate } from "./starters";

/** The engine's own rule for a project's chat. Another chat's id in project.json must not open it here. */
export function isProjectChat(
  chat: Pick<Conversation, "kind" | "state" | "about" | "parent_id" | "channel_id" | "routine_run_id">,
  slug: string,
): boolean {
  return (
    chat.kind === "direct" &&
    chat.state !== "archived" &&
    !chat.parent_id &&
    !chat.channel_id &&
    !chat.routine_run_id &&
    chat.about?.type === "app_studio" &&
    chat.about.id === slug
  );
}

export function createProjectChat(engine: Engine, workspace: string, slug: string, name: string) {
  return engine.call(
    "conversations.create",
    { title: `App Studio: ${name}`, kind: "direct", about: { type: "app_studio", id: slug } },
    { workspace },
  );
}

/** A chat made by an earlier try that did not finish, so that trying again does not make a second one. */
export type HeldChat = {
  current: { engine: Engine; workspace: string; slug: string; conversationId: string } | null;
};

const refused = (message: string, recovery: string) => Object.assign(new Error(message), { recovery });

async function readIfThere(engine: Engine, workspace: string, path: string) {
  try {
    return await engine.call("files.read", { path }, { workspace });
  } catch (error) {
    if (asError(error).code === "not_found") return null;
    throw error;
  }
}

export async function createProject(
  engine: Engine,
  workspace: string,
  input: { slug: string; name: string; description: string; starter: StarterTemplate },
  held: HeldChat,
): Promise<ProjectMeta> {
  const { slug, name, starter } = input;
  const mine = () =>
    held.current?.engine === engine && held.current.workspace === workspace && held.current.slug === slug
      ? held.current.conversationId
      : null;

  const existing = await readIfThere(engine, workspace, projectMetaPath(slug));
  if (existing) {
    const parsed = parseProjectMeta(existing.text ?? "");
    // The last try saved it and only its answer was lost.
    if (parsed.ok && parsed.meta.slug === slug && parsed.meta.conversationId === mine()) return parsed.meta;
    throw refused(t("A project with this name already exists."), t("Choose another name."));
  }

  const text = serializeBlueprint(starter.create(name));
  try {
    await engine.call(
      "files.write",
      { path: appBlueprintPath(slug), text, expect_version: 0, note: `Starter: ${starter.name}` },
      { workspace },
    );
  } catch (error) {
    if (asError(error).code !== "conflict") throw error;
    const left = await readIfThere(engine, workspace, appBlueprintPath(slug));
    if (left?.text !== text) {
      throw refused(
        t("This folder already holds a different app file."),
        t("Choose another name, or check the folder in Files."),
      );
    }
  }

  const conversationId = mine() ?? (await createProjectChat(engine, workspace, slug, name)).id;
  held.current = { engine, workspace, slug, conversationId };

  const now = Date.now();
  const meta: ProjectMeta = {
    schemaVersion: PROJECT_SCHEMA_VERSION,
    slug,
    name,
    description: input.description || starter.summary,
    starterId: starter.id,
    runtime: "declarative",
    conversationId,
    createdAt: now,
    updatedAt: now,
  };
  await engine.call(
    "files.write",
    {
      path: projectMetaPath(slug),
      text: serializeProjectMeta(meta),
      expect_version: 0,
      note: "Created app project",
    },
    { workspace },
  );
  return meta;
}

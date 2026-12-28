import type { File } from "@/contracts";
import { type Engine, asError } from "@/engine";
import { t } from "@/i18n";

type Revision = Pick<File, "id" | "version">;

type Change =
  | { kind: "save"; text: string; note: string }
  | { kind: "generate"; request: string }
  | { kind: "restore"; version: number; undo: boolean };

export function changeApp(
  engine: Engine,
  workspace: string,
  slug: string,
  app: Revision,
  metadata: Revision,
  change: Change,
): Promise<File> {
  // Keep the wire shape local until the workspace regenerates the engine's operation catalogue.
  const call = engine.call.bind(engine) as unknown as (
    op: "app_studio.change",
    input: { slug: string; app: Revision; metadata: Revision; change: Change },
    options: { workspace: string },
  ) => Promise<File>;
  return call(
    "app_studio.change",
    {
      slug,
      app: { id: app.id, version: app.version },
      metadata: { id: metadata.id, version: metadata.version },
      change,
    },
    { workspace },
  );
}

export function appChangeError(error: unknown) {
  const err = asError(error);
  return { message: t(err.message), recovery: err.recovery ? t(err.recovery) : err.recovery };
}

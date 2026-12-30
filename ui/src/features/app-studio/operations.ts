import type { TestRequest, TestReport } from "./test-report";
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

export type ProjectVersion = {
  id: string;
  label: string;
  files: number;
  bytes: number;
  by: string;
  created_at: number;
};
export type ProjectVersions = {
  current: string;
  saved: boolean;
  busy: boolean;
  too_many: boolean;
  items: ProjectVersion[];
  older: boolean;
};
export type FileRevision = { id: string; version: number; sha256: string; size: number };
export type FileChange = {
  path: string;
  change: "added" | "changed" | "removed";
  then: FileRevision | null;
  now: FileRevision | null;
};
export type ProjectCompared = {
  current: string;
  app: FileRevision | null;
  changes: FileChange[];
  unchanged: number;
};

type ProjectOps = {
  "app_studio.test": [TestRequest, TestReport];
  "app_studio.versions": [{ slug: string; before: string | null }, ProjectVersions];
  "app_studio.compare": [{ slug: string; version: string }, ProjectCompared];
  "app_studio.capture": [{ slug: string }, { saved: boolean }];
  "app_studio.restore": [
    { slug: string; version: string; current: string; undo: boolean },
    { version: string; previous: string },
  ];
};

/** Operations on one saved project. */
export function projectCall<N extends keyof ProjectOps>(
  engine: Engine,
  workspace: string,
  op: N,
  input: ProjectOps[N][0],
): Promise<ProjectOps[N][1]> {
  const call = engine.call.bind(engine) as unknown as (
    op: N,
    input: ProjectOps[N][0],
    options: { workspace: string },
  ) => Promise<ProjectOps[N][1]>;
  return call(op, input, { workspace });
}

export function appChangeError(error: unknown) {
  const err = asError(error);
  return { message: t(err.message), recovery: err.recovery ? t(err.recovery) : err.recovery };
}

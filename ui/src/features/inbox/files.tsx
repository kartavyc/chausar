import { useQueries } from "@tanstack/react-query";
import { FileText, Paperclip, X } from "lucide-react";
import { useState } from "react";
import type { InboxMessage } from "@/contracts";
import { opQuery, useEngine, useHasAll, useWorkspace, type StoredFile } from "@/engine";
import { WorkspaceBrowse } from "@/features/chat/workspace-context";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, bytes } from "@/kit";
import { useCan } from "@/shell/role";

export type Picked = Pick<StoredFile, "id" | "name" | "path" | "version" | "sha256">;
const mb = 1024 * 1024;
const needs = ["files.list", "files.get", "files.preview", "files.read"] as const;

function restricted(f: StoredFile) {
  if (f.state !== "live" || f.withheld != null || f.draft || f.missing?.length)
    return t("Only finished files that are cleared for sharing can be attached.");
  if (f.size > 16 * mb) return t("Choose a file under 16 MB.");
  if (/[\p{Cc}\p{Bidi_Control}]/u.test(f.name)) return t("Rename this file before attaching it.");
}

export function selections(files: Picked[]) {
  if (!files.length) return {};
  return {
    files: files.map((f) => f.id),
    expect: files.map(({ id, name, path, version, sha256 }) => ({ id, name, path, version, sha256 })),
  };
}

function isPick(f: unknown): f is Picked {
  if (!f || typeof f !== "object") return false;
  const p = f as Partial<Picked>;
  return (
    !!p.id &&
    typeof p.id === "string" &&
    !!p.name &&
    typeof p.name === "string" &&
    !!p.path &&
    typeof p.path === "string" &&
    typeof p.sha256 === "string" &&
    /^[a-f0-9]{64}$/.test(p.sha256) &&
    typeof p.version === "number" &&
    p.version > 0 &&
    Number.isSafeInteger(p.version)
  );
}

// Older drafts may refer to file ids alone, or carry uploaded bytes. Never
// send those from an innocuous-looking text row or silently substitute files.
export function savedFiles(d: InboxMessage): Picked[] | "review" | null {
  const m = (d.meta ?? {}) as Record<string, unknown>;
  const { files = [], expect = [], attachments = [] } = m;
  if (
    !Array.isArray(files) ||
    !Array.isArray(expect) ||
    !Array.isArray(attachments) ||
    attachments.length ||
    d.attachments.length
  )
    return "review";
  if (!files.length && !expect.length && !m.file_review) return null;
  if (
    typeof m.file_review !== "string" ||
    !m.file_review ||
    !files.length ||
    files.length > 10 ||
    new Set(files).size !== files.length ||
    files.length !== expect.length ||
    !expect.every((f, i) => isPick(f) && f.id === files[i])
  )
    return "review";
  return expect;
}

export function useSelection(
  picks: Picked[],
  allowed: boolean,
  saved = false,
  extra?: (file: StoredFile) => string | undefined,
) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const can = useCan();
  const enabled = useHasAll(needs) && allowed && needs.every(can);
  const checks = useQueries({
    queries: picks.map(({ id }) => ({
      ...opQuery(engine, ws, "files.get", { id }, ["files"]),
      enabled,
      refetchOnMount: "always" as const,
    })),
  });
  const total = checks.reduce((n, q) => n + (enabled ? (q.data?.size ?? 0) : 0), 0);
  const rows = picks.map((pin, i) => {
    const q = checks[i];
    const f = enabled ? q?.data : undefined;
    const warning =
      !enabled || q?.isError
        ? t("This file is no longer available for this reply.")
        : !f
          ? t("Checking the file")
          : f.id !== pin.id ||
              f.version !== pin.version ||
              f.path !== pin.path ||
              f.name !== pin.name ||
              f.sha256 !== pin.sha256
            ? saved
              ? t("This file changed. Copy the text and attach the correct version in a new reply.")
              : t("This file changed. Remove it and choose the version you want.")
            : (restricted(f) ?? extra?.(f));
    return { pin, warning, size: warning ? undefined : f?.size };
  });
  const full = total > 20 * mb ? t("Together, attachments must fit within 20 MB.") : undefined;
  const blocked = full ?? rows.find((row) => row.warning)?.warning;
  function why(f: StoredFile) {
    if (picks.some((p) => p.id === f.id || p.name.toLowerCase() === f.name.toLowerCase()))
      return t("A file with this name is already attached.");
    if (picks.length >= 10) return t("You can attach up to 10 files.");
    return (
      restricted(f) ??
      extra?.(f) ??
      (total + f.size > 20 * mb ? t("Together, attachments must fit within 20 MB.") : undefined)
    );
  }
  return { rows, why, enabled, blocked, full };
}

type Selection = ReturnType<typeof useSelection>;

export function Attach({
  selection,
  recipient,
  disabled,
  add,
}: {
  selection: Selection;
  recipient: string;
  disabled: boolean;
  add: (p: Picked) => void;
}) {
  const [open, show] = useState(false);
  if (!selection.enabled) return null;
  return (
    <>
      <Button icon={Paperclip} disabled={disabled} onClick={() => show(true)}>
        {t("Attach a file")}
      </Button>
      {open && !disabled && (
        <Dialog open onOpenChange={show} title={t("Attach a file")} width="lg">
          <p className="mb-3 text-sm text-fg2 wrap-anywhere">
            {t(
              "Choose a file from this workspace for {recipient}. Only the version you review will be sent.",
              { recipient },
            )}
          </p>
          <WorkspaceBrowse
            why={selection.why}
            close={() => show(false)}
            attach={(f) => {
              if (!selection.why(f))
                add({ id: f.id, name: f.name, path: f.path, sha256: f.sha256, version: f.version });
            }}
          />
        </Dialog>
      )}
    </>
  );
}

export function FileList({
  selection,
  remove,
  disabled,
}: {
  selection: Selection;
  remove?: (pin: Picked) => void;
  disabled?: boolean;
}) {
  if (!selection.rows.length) return null;
  return (
    <div className="flex min-w-0 flex-col gap-1">
      {selection.rows.map(({ pin, size, warning }) => (
        <div key={pin.id} className="flex items-center gap-2 rounded-md border border-line px-3 py-2">
          <FileText size={16} aria-hidden className="shrink-0 text-mute" />
          <div className="min-w-0 flex-1 text-sm wrap-anywhere">
            <p className="font-medium">
              <bdi>{pin.name}</bdi>
            </p>
            <p className="text-xs text-mute">
              {t("Version {n}", { n: pin.version })}
              {size != null && " · " + bytes(size)}
              {pin.path !== pin.name && (
                <>
                  {" "}
                  · <bdi>{pin.path}</bdi>
                </>
              )}
            </p>
            {warning && (
              <p role="status" className="text-fail">
                {warning}
              </p>
            )}
          </div>
          {remove && (
            <IconButton
              label={t("Remove {file} from reply", { file: pin.name })}
              icon={X}
              disabled={disabled}
              onClick={() => remove(pin)}
            />
          )}
        </div>
      ))}
      {selection.full && (
        <p role="status" className="text-sm text-fail">
          {selection.full}
        </p>
      )}
    </div>
  );
}

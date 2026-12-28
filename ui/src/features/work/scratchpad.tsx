import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState, type FormEvent, type RefObject } from "react";
import type { Scratchpad, ScratchpadScope } from "@/contracts";
import { asError, opQuery, useCall, useEngine, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, Waiting, confirm } from "@/kit";
import { may } from "@/shell/role";
import { bodySize, sensitive } from "./notebook";

type Edit = { base: Scratchpad; text: string };

const name = (scope: ScratchpadScope) => (scope === "shared" ? t("Shared notes") : t("Personal notes"));

export function ScratchpadButton({ scope }: { scope: ScratchpadScope }) {
  const workspace = useWorkspace();
  const status = useStatus();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const hasRead = useHas("tasks.scratchpad");
  const hasSave = useHas("tasks.save_scratchpad");
  const [opened, setOpened] = useState<string>();
  const trigger = useRef<HTMLButtonElement>(null);
  const reader = status.state === "online" && !me.error ? me.data : undefined;
  const readable =
    reader &&
    hasRead &&
    may(reader, "tasks.scratchpad") &&
    (!reader.workspaces || reader.workspaces.includes(workspace.id)) &&
    (reader.role !== "viewer" || scope === "shared");
  const writable = hasSave && reader?.role !== "viewer" && may(reader, "tasks.save_scratchpad");
  const current = readable
    ? JSON.stringify([workspace.id, scope, reader.device_id, reader.role, writable])
    : undefined;
  // Close with the old context, even if this trigger is reused by the surrounding page.
  if (opened && opened !== current) setOpened(undefined);
  if (!current) return null;
  return (
    <>
      <Button ref={trigger} size="sm" kind="ghost" aria-haspopup="dialog" onClick={() => setOpened(current)}>
        {name(scope)}
      </Button>
      {opened === current && (
        <ScratchpadDialog
          scope={scope}
          owner={reader?.role === "owner"}
          writable={writable}
          returnTo={trigger}
          close={() => setOpened(undefined)}
        />
      )}
    </>
  );
}

function ScratchpadDialog({
  scope,
  owner,
  writable,
  returnTo,
  close,
}: {
  scope: ScratchpadScope;
  owner: boolean;
  writable: boolean;
  returnTo: RefObject<HTMLButtonElement | null>;
  close: () => void;
}) {
  const workspace = useWorkspace();
  const engine = useEngine();
  const call = useCall();
  const cache = useQueryClient();
  const id = useId();
  const options = opQuery(engine, workspace.id, "tasks.scratchpad", { scope });
  // A new dialog makes a fresh, authorized read and never renders a closed dialog's cached text.
  const queryKey = [...options.queryKey, id] as const;
  const read = useQuery<Scratchpad, EngineError>({ ...options, queryKey, gcTime: 0, retry: false });
  const [edit, setEdit] = useState<Edit>();
  const [failure, setFailure] = useState<EngineError>();
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const request = useRef<AbortController>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const submit = useRef<HTMLButtonElement>(null);
  useEffect(() => () => request.current?.abort(), []);

  const latest = read.error ? undefined : read.data;
  const draft = edit?.text ?? latest?.text ?? "";
  const dirty = edit !== undefined && edit.base.text !== draft;
  const changed = !!(
    dirty &&
    latest &&
    (latest.revision !== edit.base.revision || failure?.code === "conflict")
  );
  const accessLost =
    failure && ["denied", "not_found", "auth_required", "not_allowed_now"].includes(failure.code)
      ? failure
      : undefined;
  const problem = sensitive(draft)
    ? t("Remove passwords, keys or codes before saving.")
    : /[\u202a-\u202e\u2066-\u2069]/.test(draft) ||
        /\p{Cc}/u.test(draft.replace(/[\t\n\r]/g, "")) ||
        draft.length > bodySize
      ? t("Remove hidden direction marks and check the length.")
      : undefined;

  const dismiss = async () => {
    if (request.current) return;
    if (!dirty || (await confirm({ title: t("Discard these edits?"), action: t("Discard"), danger: true })))
      close();
  };

  const save = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!writable || !latest || !dirty || problem || changed || accessLost || request.current) return;
    const controller = new AbortController();
    request.current = controller;
    setFailure(undefined);
    setSaved(false);
    setSaving(true);
    try {
      const result = await call(
        "tasks.save_scratchpad",
        { scope, revision: edit.base.revision, text: draft },
        controller.signal,
      );
      if (controller.signal.aborted) return;
      await cache.cancelQueries({ queryKey, exact: true });
      if (controller.signal.aborted) return;
      // An intervening read can already have observed a teammate's newer revision.
      cache.setQueryData<Scratchpad>(queryKey, (current) =>
        !current || current.revision === edit.base.revision ? result : current,
      );
      setEdit(undefined);
      setSaved(true);
      void read.refetch();
    } catch (error) {
      if (controller.signal.aborted) return;
      const failure = asError(error);
      setFailure(failure);
      if (failure.code === "conflict") void read.refetch();
    } finally {
      if (!controller.signal.aborted) {
        request.current = null;
        setSaving(false);
        if (submit.current === document.activeElement) field.current?.focus();
      }
    }
  };

  const about =
    scope === "shared"
      ? t(
          "People with access to notes in {workspace} can read them. Workspace exports include these notes.",
          { workspace: workspace.name },
        )
      : t("Saved on this server for {workspace}.", { workspace: workspace.name }) +
        " " +
        (owner
          ? t("Other owner devices can read these notes.")
          : t("Your linked devices can read these notes.")) +
        " " +
        t("Workspace exports leave these notes out.");

  return (
    <Dialog
      open
      title={name(scope)}
      about={about}
      returnTo={returnTo}
      onOpenChange={(open) => !open && void dismiss()}
      actions={
        <>
          <Button disabled={saving} onClick={() => void dismiss()}>
            {t("Done")}
          </Button>
          {writable && latest && !accessLost && (
            <Button
              ref={submit}
              form={id}
              type="submit"
              kind="primary"
              busy={saving}
              disabled={!dirty || !!problem || changed}
            >
              {t("Save notes")}
            </Button>
          )}
        </>
      }
    >
      {read.error ? (
        <ErrorNote error={read.error} onRetry={() => void read.refetch()} />
      ) : accessLost ? (
        <ErrorNote error={accessLost} />
      ) : latest ? (
        <form id={id} className="space-y-3" onSubmit={(event) => void save(event)}>
          <Field
            label={t("Note text")}
            error={problem}
            hint={writable && t("{count} of {limit}", { count: draft.length, limit: bodySize })}
          >
            <Textarea
              ref={field}
              autoComplete="off"
              className="min-h-36"
              maxLength={bodySize}
              readOnly={!writable || saving}
              spellCheck={false}
              value={draft}
              onChange={(event) => {
                const text = event.target.value;
                const base = edit?.base ?? latest;
                setEdit(text === base.text ? undefined : { base, text });
                if (failure?.code !== "conflict" || text === base.text) setFailure(undefined);
                setSaved(false);
              }}
            />
          </Field>
          {changed && edit && (
            <div className="space-y-2 rounded-lg border border-line p-3">
              <p role="alert">
                {t("These notes changed elsewhere. Review the latest text before saving your edits over it.")}
              </p>
              {latest.revision !== edit.base.revision ? (
                <>
                  <h3 className="font-medium">{t("Latest saved text")}</h3>
                  <p className="max-h-36 overflow-auto whitespace-pre-wrap wrap-anywhere" tabIndex={0}>
                    {latest.text || t("The saved notes are empty.")}
                  </p>
                  <Button
                    type="button"
                    size="sm"
                    disabled={saving}
                    onClick={() => {
                      setEdit(draft === latest.text ? undefined : { base: latest, text: draft });
                      setFailure(undefined);
                      field.current?.focus();
                    }}
                  >
                    {t("Keep my edits")}
                  </Button>
                </>
              ) : null}
            </div>
          )}
          {failure && failure.code !== "conflict" && <ErrorNote error={failure} />}
          {saved && <p role="status">{t("Notes saved")}</p>}
          <Button
            size="sm"
            kind="ghost"
            busy={read.isFetching}
            disabled={saving}
            onClick={() => void read.refetch()}
          >
            {t("Check saved notes")}
          </Button>
        </form>
      ) : (
        <Waiting rows={2} />
      )}
    </Dialog>
  );
}

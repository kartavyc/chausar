import {
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type FormEvent,
  type RefObject,
} from "react";
import type { Profile } from "@/contracts";
import { useCurrentServer, useEngine, useOp, useStatus, useWorkspace, workspaceHere } from "@/engine";
import { currentServer, servers } from "@/engine/servers";
import { locale, t } from "@/i18n";
import { Button, Field, Input } from "@/kit";
import {
  hasSigninRevision,
  localSigninOwner,
  savedSigninsSession,
  signinOrigin,
  type InvokeSignins,
  type SigninEntry,
} from "./saved-signins-session";

type Session = ReturnType<typeof savedSigninsSession>;
type Native = {
  core?: { invoke?: InvokeSignins };
  webview?: { getCurrentWebview(): { label: string } };
  window?: { getCurrentWindow(): { label: string } };
};

export function SavedSignins({ profile }: { profile: Pick<Profile, "id" | "kind"> }) {
  const server = useCurrentServer();
  const status = useStatus();
  const workspace = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const desktop = typeof window === "undefined" ? undefined : window;
  const native = desktop?.__TAURI__ as Native | undefined;
  const invoke = native?.core?.invoke;
  const label = native?.webview?.getCurrentWebview().label;
  const eligible =
    desktop &&
    invoke &&
    label &&
    /^main(-\d+)?$/.test(label) &&
    label === native?.window?.getCurrentWindow().label &&
    status.state === "online" &&
    workspace.state === "active" &&
    !me.error &&
    localSigninOwner(desktop.location, desktop.__CHAUSAR__, server, me.data, profile.kind);
  if (!eligible || !invoke) return null;
  return (
    <SigninDisclosure
      key={JSON.stringify([server.id, workspace.id, profile.id])}
      invoke={invoke}
      workspace={workspace.id}
      profile={profile.id}
    />
  );
}

function SigninDisclosure({
  invoke,
  workspace,
  profile,
}: {
  invoke: InvokeSignins;
  workspace: string;
  profile: string;
}) {
  const [open, show] = useState(false);
  const id = useId();
  return (
    <section className="grid gap-2 rounded-md border border-line p-3">
      <div>
        <Button aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => show(!open)}>
          {t("Saved sign-ins")}
        </Button>
      </div>
      {open && <SigninManager id={id} invoke={invoke} workspace={workspace} profile={profile} />}
    </section>
  );
}

function SigninManager({
  id,
  invoke,
  workspace,
  profile,
}: {
  id: string;
  invoke: InvokeSignins;
  workspace: string;
  profile: string;
}) {
  const engine = useEngine();
  const server = useCurrentServer();
  const status = useStatus();
  const session = useMemo(
    () =>
      savedSigninsSession(invoke, workspace, profile, () => {
        const selected = currentServer(servers.get());
        return (
          engine.getStatus() === status &&
          selected?.id === server.id &&
          selected.url === server.url &&
          selected.token === server.token &&
          workspaceHere(server.id) === workspace
        );
      }),
    [invoke, workspace, profile, engine, status, server],
  );
  const state = useSyncExternalStore(session.subscribe, session.getState, session.getState);
  const lock = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const check = () => void session.check(!document.hidden && document.hasFocus());
    const pagehide = () => session.lock();
    const timer = window.setInterval(check, 15_000);
    window.addEventListener("focus", check);
    document.addEventListener("visibilitychange", check);
    window.addEventListener("pagehide", pagehide);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", check);
      document.removeEventListener("visibilitychange", check);
      window.removeEventListener("pagehide", pagehide);
      session.lock();
    };
  }, [session]);

  const message = {
    expired: t("Saved sign-ins locked. Unlock them to continue."),
    conflict: t(
      "A sign-in for that site already exists, or the entry changed. Check the list and try again.",
    ),
    invalid: t("Enter an exact HTTPS origin and a username and password within the allowed lengths."),
    limit: t("This browser profile has too many saved sign-ins."),
    unavailable: t("Saved sign-ins are unavailable on this desktop. Try opening them again."),
  };
  return (
    <div id={id} className="grid gap-3">
      <p className="text-sm text-fg2">
        {t(
          "Save one sign-in per HTTPS origin in this profile. Saved usernames and passwords cannot be viewed here.",
        )}
      </p>
      <p className="text-sm text-fg2">
        {t(
          "Saved sign-ins lock after five minutes. Saving, replacing, or deleting a sign-in restarts the timer.",
        )}
      </p>
      <div>
        <Button
          ref={lock}
          busy={state.phase === "opening"}
          onClick={state.phase === "unlocked" ? session.lock : () => void session.unlock()}
        >
          {state.phase === "unlocked" ? t("Lock saved sign-ins") : t("Unlock saved sign-ins")}
        </Button>
      </div>
      {state.problem && (
        <p role="alert" className="text-sm text-fail">
          {message[state.problem]}
        </p>
      )}
      {state.phase === "unlocked" && (
        <SigninEntries
          entries={state.entries}
          pending={state.pending}
          change={session.change}
          lockButton={lock}
        />
      )}
    </div>
  );
}

type Edit = { kind: "save"; target?: SigninEntry } | { kind: "delete"; target: SigninEntry };

function SigninEntries({
  entries,
  pending,
  change,
  lockButton,
}: {
  entries: readonly SigninEntry[];
  pending?: boolean;
  change: Session["change"];
  lockButton: RefObject<HTMLButtonElement | null>;
}) {
  const [edit, setEdit] = useState<Edit>();
  const [targetChanged, setTargetChanged] = useState(false);
  const area = useRef<HTMLDivElement>(null);
  const add = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const focusAfterEdit = useRef(false);
  // Drop the editor in the same render as the new list, so its inputs can be cleared on unmount.
  if (edit?.target && !hasSigninRevision(entries, edit.target)) {
    setEdit(undefined);
    setTargetChanged(true);
  }

  useLayoutEffect(() => {
    const node = area.current;
    const lock = lockButton.current;
    return () => {
      if (node?.contains(document.activeElement)) lock?.focus();
    };
  }, [lockButton]);
  useLayoutEffect(() => {
    if (edit?.kind === "delete") cancel.current?.focus();
    if (
      !edit &&
      !pending &&
      (focusAfterEdit.current || (targetChanged && document.activeElement === document.body))
    ) {
      focusAfterEdit.current = false;
      add.current?.focus();
    }
  }, [edit, pending, targetChanged]);
  function startEditing(next: Edit) {
    setTargetChanged(false);
    setEdit(next);
  }
  function stopEditing() {
    focusAfterEdit.current = true;
    setEdit(undefined);
  }

  const format = new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeStyle: "short" });
  return (
    <div ref={area} className="grid gap-3" aria-busy={pending}>
      {targetChanged && (
        <p role="status" className="text-sm text-fg2">
          {t("That saved sign-in changed or was deleted. Check the updated list.")}
        </p>
      )}
      {entries.length ? (
        <ul className="divide-y divide-line">
          {entries.map((entry) => (
            <li key={entry.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
              <div className="min-w-0">
                <bdi className="block break-all font-medium">{entry.origin}</bdi>
                <p className="text-sm text-fg2">
                  {t("Updated {date}", { date: format.format(entry.updated_at) })}
                </p>
              </div>
              <div className="flex flex-wrap gap-2">
                <Button
                  size="sm"
                  disabled={pending || !!edit}
                  aria-label={t("Replace sign-in for {site}", { site: entry.origin })}
                  onClick={() => startEditing({ kind: "save", target: entry })}
                >
                  {t("Replace")}
                </Button>
                <Button
                  size="sm"
                  disabled={pending || !!edit}
                  aria-label={t("Delete sign-in for {site}", { site: entry.origin })}
                  onClick={() => startEditing({ kind: "delete", target: entry })}
                >
                  {t("Delete")}
                </Button>
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("No saved sign-ins in this profile.")}</p>
      )}
      <div>
        <Button ref={add} disabled={pending || !!edit} onClick={() => startEditing({ kind: "save" })}>
          {t("Add sign-in")}
        </Button>
      </div>
      {edit?.kind === "save" && (
        <SigninForm
          target={edit.target}
          cancel={stopEditing}
          save={(credentials) => {
            stopEditing();
            void change({ kind: "save", target: edit.target, credentials });
          }}
        />
      )}
      {edit?.kind === "delete" && (
        <div className="grid gap-2 rounded-md border border-line p-3">
          <p>{t("Delete the saved sign-in for {site}?", { site: edit.target.origin })}</p>
          <div className="flex flex-wrap gap-2">
            <Button ref={cancel} onClick={stopEditing}>
              {t("Cancel")}
            </Button>
            <Button
              kind="danger"
              onClick={() => {
                stopEditing();
                void change(edit);
              }}
            >
              {t("Delete saved sign-in")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

// Only the live inputs contain the values until explicit submission.
export function SigninForm({
  target,
  cancel,
  save,
}: {
  target?: SigninEntry;
  cancel: () => void;
  save: (credentials: { origin: string; username: string; password: string }) => void;
}) {
  const origin = useRef<HTMLInputElement>(null);
  const username = useRef<HTMLInputElement>(null);
  const password = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    const fields = [origin.current, username.current, password.current];
    if (origin.current) {
      origin.current.value = target?.origin ?? "";
      origin.current.focus();
    }
    return () => {
      for (const field of fields) if (field) field.value = "";
    };
  }, [target?.origin]);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!origin.current || !username.current || !password.current) return;
    const url = signinOrigin(origin.current.value);
    if (!url) {
      origin.current.setCustomValidity(t("Enter an exact HTTPS origin, including the port if needed."));
      origin.current.reportValidity();
      return;
    }
    const credentials = { origin: url, username: username.current.value, password: password.current.value };
    origin.current.value = username.current.value = password.current.value = "";
    save(credentials);
  }
  return (
    <form autoComplete="off" className="grid gap-3 rounded-md border border-line p-3" onSubmit={submit}>
      {target && <p className="text-sm text-fg2">{t("Enter the full replacement username and password.")}</p>}
      <Field
        label={t("HTTPS origin")}
        hint={t("Enter the site address with no path, for example https://example.com.")}
      >
        <Input
          ref={origin}
          type="url"
          autoComplete="off"
          autoCorrect="off"
          spellCheck={false}
          required
          maxLength={512}
          defaultValue={target?.origin}
          onInput={(e) => e.currentTarget.setCustomValidity("")}
        />
      </Field>
      <Field label={t("Username")}>
        <Input
          ref={username}
          autoComplete="off"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          required
          maxLength={1024}
        />
      </Field>
      <Field label={t("Password")}>
        <Input ref={password} type="password" autoComplete="off" required maxLength={4096} />
      </Field>
      <div className="flex flex-wrap gap-2">
        <Button onClick={cancel}>{t("Cancel")}</Button>
        <Button type="submit" kind="primary">
          {target ? t("Replace sign-in") : t("Save sign-in")}
        </Button>
      </div>
    </form>
  );
}

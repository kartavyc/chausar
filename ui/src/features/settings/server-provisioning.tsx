import { useEffect, useRef, useState } from "react";
import { asError, useCall, useCurrentServer, useHasAll, useOp, useStatus, WorkspaceScope } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, Input, Section, Select, Waiting, toast } from "@/kit";

const setting = { key: "server.provisioning" };
const defaults = { currency: "INR", timezone: "Asia/Kolkata", language: "en" } as const;
const languages = [
  { value: "en", label: "English" },
  { value: "hi", label: "हिन्दी" },
] as const;
type Language = (typeof languages)[number]["value"];
type Place = { currency: string; timezone: string; language: Language };
type Provisioning = {
  workspace_defaults?: Partial<Place>;
  max_email_accounts?: number | null;
  max_workspaces?: number | null;
};
type Fields = Place & { accounts: string; workspaces: string };

export function useServerProvisioningAccess() {
  const server = useCurrentServer();
  const host = window.__CHAUSAR__;
  const online = useStatus().state === "online";
  const supported = useHasAll(["settings.get", "settings.set"]);
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return (
    online &&
    supported &&
    !me.error &&
    me.data?.host_owner === true &&
    host?.platform === "desktop" &&
    host.url === server.url &&
    host.token === server.token
  );
}

export function ServerProvisioning() {
  return (
    <WorkspaceScope workspace={null}>
      <ProvisioningEditor />
    </WorkspaceScope>
  );
}

const scope = () =>
  t(
    "These defaults apply to new workspaces on this server. Archived workspaces count toward the workspace limit. The email account limit applies when a new account is verified.",
  );

function fieldsFrom(value: Provisioning | null): Fields {
  return {
    currency: String(value?.workspace_defaults?.currency ?? defaults.currency)
      .trim()
      .toUpperCase(),
    timezone: String(value?.workspace_defaults?.timezone ?? defaults.timezone),
    language: value?.workspace_defaults?.language === "hi" ? "hi" : defaults.language,
    accounts: String(value?.max_email_accounts ?? ""),
    workspaces: String(value?.max_workspaces ?? ""),
  };
}

function limitError(value: string, min: number) {
  if (!value || (/^\d+$/.test(value) && Number.isSafeInteger(Number(value)) && Number(value) >= min))
    return undefined;
  return t("Enter a whole number of at least {min}, or leave the field blank.", { min });
}

function payload(place: Place, accounts: string, workspaces: string): Provisioning | null {
  const value: Provisioning = {};
  const overrides: Partial<Place> = {};
  if (place.currency !== defaults.currency) overrides.currency = place.currency;
  if (place.timezone !== defaults.timezone) overrides.timezone = place.timezone;
  if (place.language !== defaults.language) overrides.language = place.language;
  if (Object.keys(overrides).length) value.workspace_defaults = overrides;
  if (accounts) value.max_email_accounts = Number(accounts);
  if (workspaces) value.max_workspaces = Number(workspaces);
  return Object.keys(value).length ? value : null;
}

function ProvisioningEditor() {
  const query = useOp("settings.get", setting);
  const call = useCall();
  const [draft, edit] = useState<{ baseline: string; fields: Fields }>();
  const [review, setReview] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const [changed, setChanged] = useState(false);
  const pending = useRef<AbortController>(null);
  useEffect(() => () => pending.current?.abort(), []);

  const baseline = JSON.stringify(query.data);
  const saved = fieldsFrom(query.data as Provisioning | null);
  const fields = draft?.fields ?? saved;
  const stale = changed || (draft !== undefined && draft.baseline !== baseline);
  const blocked = busy || stale || query.isFetching || query.isError;
  const currency = fields.currency.trim() || defaults.currency;
  const place = {
    currency: currency.toUpperCase(),
    timezone: fields.timezone.trim() || defaults.timezone,
    language: fields.language,
  };
  const accounts = fields.accounts.trim();
  const workspaces = fields.workspaces.trim();
  const currencyError = !/^[a-zA-Z]{3}$/.test(currency)
    ? t("Use a three-letter currency code, such as INR.")
    : undefined;
  const accountsError = limitError(accounts, 0);
  const workspacesError = limitError(workspaces, 1);
  const value = payload(place, accounts, workspaces);
  const dirty = JSON.stringify(value) !== JSON.stringify(payload(saved, saved.accounts, saved.workspaces));
  const canReview = dirty && !blocked && !currencyError && !accountsError && !workspacesError;

  function change<K extends keyof Fields>(field: K, value: Fields[K]) {
    if (blocked || review) return;
    setError(undefined);
    edit({ baseline: draft?.baseline ?? baseline, fields: { ...fields, [field]: value } });
  }

  function reload() {
    edit(undefined);
    setReview(false);
    setChanged(false);
    setError(undefined);
    void query.refetch();
  }

  async function save() {
    if (!draft || !review || !canReview || pending.current) return;
    const request = new AbortController();
    pending.current = request;
    setBusy(true);
    try {
      // Settings have no revision argument. Re-read before replacing the saved value.
      const current = await call("settings.get", setting, request.signal);
      if (request.signal.aborted) return;
      if (JSON.stringify(current) !== draft.baseline) {
        setChanged(true);
        void query.refetch();
        return;
      }
      await call("settings.set", { ...setting, value }, request.signal);
      if (request.signal.aborted) return;
      await query.refetch();
      if (request.signal.aborted) return;
      edit(undefined);
      setReview(false);
      toast(t("Saved"));
    } catch (cause) {
      if (request.signal.aborted) return;
      setError(asError(cause));
      setReview(false);
    } finally {
      pending.current = null;
      if (!request.signal.aborted) setBusy(false);
    }
  }

  const staleNote = stale && (
    <ErrorNote
      error={{ message: t("These settings changed. Load the saved values before editing again.") }}
      action={
        <Button size="sm" disabled={busy} onClick={reload}>
          {t("Load saved settings")}
        </Button>
      }
    />
  );

  return (
    <Section title={t("New workspace defaults and limits")}>
      <p className="mb-4 text-sm text-fg2">{scope()}</p>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={reload} />
      ) : query.data === undefined ? (
        <Waiting rows={2} />
      ) : (
        <form
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (canReview) setReview(true);
          }}
        >
          <Field label={t("Default currency")} error={currencyError}>
            <Input
              value={fields.currency}
              placeholder={defaults.currency}
              onChange={(e) => change("currency", e.target.value)}
              disabled={blocked}
            />
          </Field>
          <Field label={t("Default time zone")} hint={t("Use a time zone name such as Asia/Kolkata.")}>
            <Input
              value={fields.timezone}
              placeholder={defaults.timezone}
              onChange={(e) => change("timezone", e.target.value)}
              disabled={blocked}
            />
          </Field>
          <Field label={t("Default language")}>
            <Select
              value={fields.language}
              options={[...languages]}
              onChange={(value) => change("language", value)}
              disabled={blocked}
            />
          </Field>
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label={t("Maximum verified email accounts")} error={accountsError}>
              <Input
                inputMode="numeric"
                value={fields.accounts}
                placeholder={t("No limit")}
                onChange={(e) => change("accounts", e.target.value)}
                disabled={blocked}
              />
            </Field>
            <Field label={t("Maximum workspaces")} error={workspacesError}>
              <Input
                inputMode="numeric"
                value={fields.workspaces}
                placeholder={t("No limit")}
                onChange={(e) => change("workspaces", e.target.value)}
                disabled={blocked}
              />
            </Field>
          </div>
          {error && <ErrorNote error={error} />}
          {!review && staleNote}
          <Button kind="primary" type="submit" disabled={!canReview}>
            {t("Review settings")}
          </Button>
        </form>
      )}
      {review && (
        <Dialog
          open
          title={t("Review server settings")}
          about={scope()}
          onOpenChange={(open) => !open && !busy && setReview(false)}
          actions={
            <>
              <Button disabled={busy} onClick={() => setReview(false)}>
                {t("Edit")}
              </Button>
              <Button kind="primary" busy={busy} disabled={!canReview} onClick={() => void save()}>
                {t("Save")}
              </Button>
            </>
          }
        >
          <Facts
            rows={[
              [t("Default currency"), place.currency],
              [t("Default time zone"), place.timezone],
              [t("Default language"), place.language === "hi" ? "हिन्दी" : "English"],
              [t("Maximum verified email accounts"), value?.max_email_accounts ?? t("No limit")],
              [t("Maximum workspaces"), value?.max_workspaces ?? t("No limit")],
            ]}
          />
          {staleNote}
        </Dialog>
      )}
    </Section>
  );
}

import { useLayoutEffect, useRef, useState, type FormEvent, type RefObject } from "react";
import { locale, t } from "@/i18n";
import { Button, Field, Input, Select } from "@/kit";
import {
  hasSigninRevision,
  signinOrigin,
  type ContactFillResult,
  type savedSigninsSession,
  type SigninEntry,
} from "./saved-signins-session";

type Session = ReturnType<typeof savedSigninsSession>;

function contactFields() {
  return [
    { value: "name", label: t("Full name") },
    { value: "email", label: t("Email") },
    { value: "tel", label: t("Phone number") },
    { value: "address-line1", label: t("Address line 1") },
    { value: "address-line2", label: t("Address line 2") },
    { value: "address-level2", label: t("City") },
    { value: "address-level1", label: t("State or region") },
    { value: "postal-code", label: t("Postal code") },
    { value: "country-name", label: t("Country name") },
  ];
}

type Edit = { kind: "save"; target?: SigninEntry } | { kind: "delete"; target: SigninEntry };

export function ContactEntries({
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
  const [editor, setEditor] = useState<Edit>();
  const [stale, setStale] = useState(false);
  const area = useRef<HTMLDivElement>(null);
  const add = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);

  if (editor?.target && !hasSigninRevision(entries, editor.target)) {
    setEditor(undefined);
    setStale(true);
  }

  useLayoutEffect(() => {
    const node = area.current;
    const lock = lockButton.current;
    return () => {
      if (node?.contains(document.activeElement)) lock?.focus();
    };
  }, [lockButton]);
  useLayoutEffect(() => {
    if (editor?.kind === "delete") cancel.current?.focus();
    if (!editor && !pending && (refocus.current || (stale && document.activeElement === document.body))) {
      refocus.current = false;
      add.current?.focus();
    }
  }, [editor, pending, stale]);

  function edit(next?: Edit) {
    if (!next) refocus.current = true;
    setStale(false);
    setEditor(next);
  }

  const date = new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeStyle: "short" });
  return (
    <div ref={area} className="grid gap-3" aria-busy={pending}>
      {stale && (
        <p role="status">{t("That contact profile changed or was deleted. Check the updated list.")}</p>
      )}
      {entries.length ? (
        <ul className="divide-y divide-line">
          {entries.map((entry) => (
            <li key={entry.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
              <div className="min-w-0">
                <bdi className="block break-all font-medium">{entry.origin}</bdi>
                <p className="text-sm text-fg2">
                  {t("Updated {date}", { date: date.format(entry.updated_at) })}
                </p>
              </div>
              <div className="flex flex-wrap gap-2">
                <Button
                  size="sm"
                  disabled={pending || !!editor}
                  aria-label={t("Replace contact profile for {site}", { site: entry.origin })}
                  onClick={() => edit({ kind: "save", target: entry })}
                >
                  {t("Replace")}
                </Button>
                <Button
                  size="sm"
                  disabled={pending || !!editor}
                  aria-label={t("Delete contact profile for {site}", { site: entry.origin })}
                  onClick={() => edit({ kind: "delete", target: entry })}
                >
                  {t("Delete")}
                </Button>
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("No contact profiles saved here.")}</p>
      )}
      <div>
        <Button ref={add} disabled={pending || !!editor} onClick={() => edit({ kind: "save" })}>
          {t("Add contact profile")}
        </Button>
      </div>
      {editor?.kind === "save" && (
        <ContactForm
          target={editor.target}
          cancel={() => edit()}
          save={(credentials) => {
            edit();
            void change({ kind: "save", target: editor.target, credentials });
          }}
        />
      )}
      {editor?.kind === "delete" && (
        <div className="grid gap-2 rounded-md border border-line p-3">
          <p>{t("Delete the contact profile for {site}?", { site: editor.target.origin })}</p>
          <div className="flex flex-wrap gap-2">
            <Button ref={cancel} onClick={() => edit()}>
              {t("Cancel")}
            </Button>
            <Button
              kind="danger"
              onClick={() => {
                edit();
                void change(editor);
              }}
            >
              {t("Delete contact profile")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

export function ContactForm({
  target,
  cancel,
  save,
}: {
  target?: SigninEntry;
  cancel: () => void;
  save: (contact: { origin: string; fields: Record<string, string> }) => void;
}) {
  const url = useRef<HTMLInputElement>(null);
  const inputs = useRef<Record<string, HTMLInputElement>>({});
  const [empty, setEmpty] = useState(false);
  useLayoutEffect(() => {
    const fields = Object.values(inputs.current);
    const origin = url.current;
    if (origin) {
      origin.value = target?.origin ?? "";
      origin.focus();
    }
    return () => {
      if (origin) origin.value = "";
      for (const field of fields) field.value = "";
    };
  }, [target?.origin]);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!url.current) return;
    const origin = signinOrigin(url.current.value);
    if (!origin) {
      url.current.setCustomValidity(t("Enter an exact HTTPS origin, including the port if needed."));
      url.current.reportValidity();
      return;
    }
    const fields = Object.fromEntries(
      Object.entries(inputs.current)
        .map(([key, input]) => [key, input.value.trim()])
        .filter(([, value]) => value),
    );
    if (!Object.keys(fields).length) {
      setEmpty(true);
      Object.values(inputs.current)[0]?.focus();
      return;
    }
    for (const input of [url.current, ...Object.values(inputs.current)]) input.value = "";
    save({ origin, fields });
  }

  return (
    <form autoComplete="off" className="grid gap-3 rounded-md border border-line p-3" onSubmit={submit}>
      {target && (
        <p className="text-sm text-fg2">
          {t("Enter every field you want to keep. Blank fields will be cleared.")}
        </p>
      )}
      <Field
        label={t("HTTPS origin")}
        hint={t("Enter the site address with no path, for example https://example.com.")}
      >
        <Input
          ref={url}
          type="url"
          dir="ltr"
          required
          maxLength={512}
          autoComplete="off"
          spellCheck={false}
          autoCorrect="off"
          onInput={(e) => e.currentTarget.setCustomValidity("")}
        />
      </Field>
      <p className="text-sm text-fg2">{t("Fill in at least one contact field.")}</p>
      {empty && (
        <p role="alert" className="text-sm text-fail">
          {t("Enter a contact value before saving.")}
        </p>
      )}
      <div className="grid gap-2 sm:grid-cols-2">
        {contactFields().map(({ value, label }) => (
          <Field key={value} label={label}>
            <Input
              ref={(input) => {
                if (input) inputs.current[value] = input;
              }}
              autoComplete="off"
              autoCorrect="off"
              spellCheck={false}
              maxLength={512}
              onInput={(e) => {
                setEmpty(false);
                e.currentTarget.setCustomValidity(
                  new TextEncoder().encode(e.currentTarget.value.trim()).length > 512
                    ? t("This contact value is too long.")
                    : "",
                );
              }}
            />
          </Field>
        ))}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button onClick={cancel}>{t("Cancel")}</Button>
        <Button type="submit" kind="primary">
          {target ? t("Replace contact profile") : t("Save contact profile")}
        </Button>
      </div>
    </form>
  );
}

export type ContactPage = {
  tab: string;
  document: string;
  origin: string;
  run: (fill: () => Promise<ContactFillResult>) => Promise<ContactFillResult>;
};

export function ContactFill({
  signin = false,
  entries,
  session,
  page,
}: {
  signin?: boolean;
  entries: readonly SigninEntry[];
  session: Session;
  page: ContactPage;
}) {
  const entry = entries.find((item) => item.origin === page.origin);
  if (!entry) {
    return (
      <p className="text-sm text-fg2">
        {signin
          ? t("Save a sign-in for this exact site in Browser profiles first.")
          : t("Save a contact profile for this exact site in Browser profiles first.")}
      </p>
    );
  }
  return (
    <SelectedContact
      signin={signin}
      key={JSON.stringify([entry.id, entry.revision])}
      entry={entry}
      session={session}
      page={page}
    />
  );
}

function SelectedContact({
  signin,
  entry,
  session,
  page,
}: {
  signin: boolean;
  entry: SigninEntry;
  session: Session;
  page: ContactPage;
}) {
  const [field, choose] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<ContactFillResult>();
  const fields = signin
    ? [
        { value: "username", label: t("Username") },
        { value: "current-password", label: t("Password") },
      ]
    : contactFields();
  const selected = fields.find(({ value }) => field === value);

  async function fill() {
    if (!selected || busy) return;
    setBusy(true);
    setResult(undefined);
    try {
      setResult(
        await page.run(() =>
          session.fill(
            entry,
            {
              tab: page.tab,
              document: page.document,
              origin: page.origin,
            },
            selected.value,
          ),
        ),
      );
    } finally {
      setBusy(false);
    }
  }

  const messages = {
    filled: t("Field filled. Review the page before submitting it yourself."),
    conflict: signin
      ? t("Check the site and select an empty sign-in field again. Some forms require manual entry.")
      : t("The page, field, or contact profile changed. Select the field again and check the site."),
    missing: t("That field is empty in the saved contact profile."),
    unavailable: t("Chausar could not confirm the fill. Check the page before trying again."),
    expired: signin
      ? t("Saved sign-ins locked. Unlock them to continue.")
      : t("Contact profiles locked. Unlock them to continue."),
    cancelled: t("The fill stopped. Check the page before trying again."),
  };
  return (
    <div className="grid gap-2" aria-busy={busy}>
      <Field label={signin ? t("Sign-in field to fill") : t("Contact field to fill")}>
        <Select
          value={field}
          options={fields}
          disabled={busy}
          onChange={(next) => {
            choose(next);
            setResult(undefined);
          }}
        />
      </Field>
      <p className="text-sm text-fg2">{t("The site can read the value as soon as it is filled.")}</p>
      <div>
        <Button
          dir="auto"
          kind="primary"
          disabled={!selected || busy}
          busy={busy}
          onClick={() => void fill()}
        >
          {selected
            ? t("Fill {field} on {site}", { field: selected.label, site: page.origin })
            : signin
              ? t("Fill sign-in field")
              : t("Fill contact field")}
        </Button>
      </div>
      {result && (
        <p role="status" className="text-sm text-fg2">
          {messages[result]}
        </p>
      )}
    </div>
  );
}

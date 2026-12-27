import { useState } from "react";
import { FileKey2 } from "lucide-react";
import type { ConnectorCard } from "@/contracts";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";

export const isGoogle = (id: string) => ["gmail", "gcal", "sheets"].includes(id);
type Client = { client_id: string; client_secret: string };
type Props = { c: ConnectorCard; submit: (values: Client) => void; busy: boolean };

// Google exports other URLs too. Only the two values the engine needs may leave the picker.
async function readClient(file: File): Promise<Client | null> {
  if (file.size > 64 * 1024) return null;
  try {
    const { client_id, client_secret } = JSON.parse(await file.text()).installed;
    if (
      typeof client_id !== "string" ||
      !/^[a-zA-Z0-9_-]+\.apps\.googleusercontent\.com$/.test(client_id) ||
      typeof client_secret !== "string" ||
      !client_secret.trim()
    )
      return null;
    return { client_id, client_secret: client_secret.trim() };
  } catch {
    return null;
  }
}

export function GoogleSetup({ c, submit, busy }: Props) {
  const [client, setClient] = useState<Client | null>(null);
  const [invalid, setInvalid] = useState(false);
  const [reading, setReading] = useState(false);
  return (
    <div className="mt-3 flex flex-col gap-3">
      <p className="text-sm text-fg2">
        {t("Choose the Desktop app file from Google Cloud. Chausar uses it to open Google sign-in.")}
      </p>
      <a
        className="text-sm text-link"
        href="https://console.cloud.google.com/auth/clients"
        target="_blank"
        rel="noopener noreferrer"
      >
        {t("Open Google Cloud")}
      </a>
      <label className="flex cursor-pointer items-center gap-2 rounded-lg border border-line p-3 focus-within:ring-2">
        <FileKey2 size={16} />
        {client ? t("Replace Google setup file") : t("Choose Google setup file (.json)")}
        <input
          className="sr-only"
          type="file"
          accept=".json,application/json"
          disabled={reading || busy}
          onChange={async (e) => {
            const file = e.currentTarget.files?.[0];
            if (!file) return;
            e.currentTarget.value = "";
            setReading(true);
            const next = await readClient(file);
            setClient(next);
            setInvalid(!next);
            setReading(false);
          }}
        />
      </label>
      {invalid && <p role="alert">{t("Choose the JSON file for a Desktop app from Google Cloud.")}</p>}
      {client && (
        <Button
          kind="primary"
          busy={busy}
          disabled={reading}
          onClick={() => {
            setClient(null);
            submit(client);
          }}
        >
          {t("Continue to Google")}
        </Button>
      )}
      <details>
        <summary className="cursor-pointer text-sm">{t("Enter details manually")}</summary>
        <form
          className="mt-3 flex flex-col gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            const values = new FormData(e.currentTarget);
            const client_id = String(values.get("client_id")).trim();
            const client_secret = String(values.get("client_secret")).trim();
            if (client_id && client_secret && !reading && !busy) {
              e.currentTarget.reset();
              setClient(null);
              submit({ client_id, client_secret });
            }
          }}
        >
          <Field label={t("Google client ID")}>
            <Input required name="client_id" autoComplete="off" />
          </Field>
          <Field label={t("Google client secret")}>
            <Input required type="password" name="client_secret" autoComplete="off" />
          </Field>
          <Button type="submit" kind="primary" disabled={reading} busy={busy}>
            {t("Continue to Google")}
          </Button>
        </form>
      </details>
      <details>
        <summary className="cursor-pointer text-sm">{t("How to set it up")}</summary>
        <ol className="mt-2 list-decimal space-y-2 pl-5 text-sm text-fg2">
          <li>
            {t(
              "Enable {name} in your Google Cloud project. Set up the consent screen and add your Google account as a test user.",
              { name: c.name + " API" },
            )}
          </li>
          <li>{t("Create a Desktop app under Clients. Download its JSON file and choose it here.")}</li>
        </ol>
      </details>
    </div>
  );
}

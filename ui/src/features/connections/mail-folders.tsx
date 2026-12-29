import { useState } from "react";
import type { Connection } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Section, Select } from "@/kit";
import { NewEmail } from "../inbox/new-email";
import { MailFolderManager } from "./mail-folder-management";

const operations = {
  outlook: {
    list: "connections.outlook_folders",
    status: "connections.outlook_folder_status",
    choose: "connections.outlook_choose_folder",
  },
  mail: {
    list: "connections.mail_folders",
    status: "connections.mail_folder_status",
    choose: "connections.mail_choose_folder",
  },
} as const;

type Connector = keyof typeof operations;

export function MailFolders({ connector }: { connector: Connector }) {
  const ops = operations[connector];
  const supported = useHasAll([ops.list, ops.status, ops.choose]);
  const accounts = useOp("connections.list", { connector }, { enabled: supported, topics: ["connections"] });
  const workspace = useWorkspace();
  const rows = accounts.error
    ? []
    : (accounts.data?.filter(
        (a) => a.workspace_id === workspace.id && a.connector === connector && a.account?.id && !a.orphaned,
      ) ?? []);
  if (!supported || rows.length === 0) return null;
  return (
    <Section title={connector === "outlook" ? t("Outlook folder sync") : t("IMAP folder sync")}>
      <p className="text-sm text-fg2">
        {t(
          "Choose additional folders to bring new mail into {workspace}. People with Inbox access can read it, and matching workflows can start. The first check records where to start.",
          { workspace: workspace.name },
        )}
      </p>
      <NewEmail />
      {rows.map((account) => (
        <Mailbox
          key={JSON.stringify([
            account.workspace_id,
            account.id,
            account.account,
            account.config,
            account.updated_at,
            account.state,
            account.belongs_to,
          ])}
          account={account}
          ops={ops}
        />
      ))}
    </Section>
  );
}

function Mailbox({ account, ops }: { account: Connection; ops: (typeof operations)[Connector] }) {
  const [folder, setFolder] = useState("");
  const input = { connection_id: account.id, account_id: account.account?.id ?? "" };
  const ready = account.state === "ready" || account.state === "needs_attention";
  const selected = useOp(ops.status, input);
  const discover = useAction(ops.list);
  const change = useAction(ops.choose, {
    onSuccess: () => {
      setFolder("");
      void selected.refetch();
    },
  });
  const active = selected.data ?? [];
  const available = discover.data?.filter((choice) => !active.some((row) => row.id === choice.id));
  const canAdd = !!available?.some((choice) => choice.id === folder) && ready && !selected.isError;

  return (
    <div className="space-y-3 rounded-xl border border-line p-3">
      <h3 className="wrap-anywhere font-medium">{account.account?.email || account.label}</h3>
      {selected.isError && (
        <p role="alert" className="text-sm text-fail">
          {t("Could not load the folders being checked.")}
        </p>
      )}
      {active.length > 0 && (
        <>
          <ul className="space-y-2">
            {active.map((entry) => (
              <li key={entry.id} className="flex flex-wrap items-center justify-between gap-2">
                <div className="min-w-0 wrap-anywhere">
                  <div>{entry.path.join(" / ") || entry.name}</div>
                  <div className="text-sm text-mute">
                    {!ready || entry.delayed
                      ? t("Folder check delayed")
                      : entry.checked_at == null
                        ? t("Waiting for the first folder check")
                        : t("Checking for new mail")}
                  </div>
                </div>
                <Button
                  size="sm"
                  disabled={change.isPending}
                  aria-label={t("Stop checking {folder}", { folder: entry.path.join(" / ") || entry.name })}
                  onClick={() => change.mutate({ ...input, folder_id: entry.id, enabled: false })}
                >
                  {t("Stop checking")}
                </Button>
              </li>
            ))}
          </ul>
          <p className="text-sm text-mute">{t("Stopping a folder check keeps mail already in Inbox.")}</p>
        </>
      )}
      {ready && (
        <>
          <div className="flex flex-wrap gap-2">
            <Button size="sm" busy={discover.isPending} onClick={() => discover.mutate(input)}>
              {t("Load folders")}
            </Button>
            {ops === operations.mail && (
              <MailFolderManager
                key={JSON.stringify([
                  account.workspace_id,
                  account.updated_at,
                  account.config,
                  account.account,
                  account.belongs_to,
                  account.state,
                ])}
                account={account}
              />
            )}
          </div>
          {available && available.length === 0 && (
            <p className="text-sm text-mute">{t("No additional folders are available.")}</p>
          )}
          {available && available.length > 0 && (
            <div className="flex flex-wrap items-end gap-2">
              <Field label={t("Additional folder")}>
                <Select
                  label={t("Additional folder")}
                  placeholder={t("Choose a folder")}
                  options={available.map((row) => ({
                    value: row.id,
                    label: row.path.join(" / ") || row.name,
                  }))}
                  value={canAdd ? folder : undefined}
                  onChange={setFolder}
                />
              </Field>
              <Button
                size="sm"
                disabled={!canAdd || change.isPending || selected.isPending}
                onClick={() => change.mutate({ ...input, folder_id: folder, enabled: true })}
              >
                {t("Check this folder for new mail")}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

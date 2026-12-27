// Only the exact list the reviewer includes goes into a request.
import { useState } from "react";
import type { AccountReplyFacts } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Textarea } from "@/kit";
import { useOwner } from "@/shell/role";

export function ReplyFacts({
  id,
  value,
  disabled,
  included,
  choose,
  refresh,
}: {
  id: string;
  value: AccountReplyFacts;
  disabled: boolean;
  included: boolean;
  choose: (on: boolean) => void;
  refresh: () => void;
}) {
  const owner = useOwner();
  const [editing, edit] = useState<AccountReplyFacts>();
  if (!value.facts.length && !owner) return null;
  return (
    <div className="min-w-0 space-y-2 rounded-md border border-line bg-surface p-3 wrap-anywhere">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="font-medium">{t("Reply facts for {account}", { account: value.account })}</p>
        {owner && (
          <Button kind="ghost" size="sm" disabled={disabled} onClick={() => edit(value)}>
            {value.facts.length ? t("Edit reply facts") : t("Add reply facts")}
          </Button>
        )}
      </div>
      {value.facts.length ? (
        <>
          <ul className="max-h-36 list-disc space-y-1 overflow-y-auto pl-4 text-fg2">
            {value.facts.map((fact, i) => (
              <li key={i}>{fact}</li>
            ))}
          </ul>
          <Checkbox
            label={t("Include these facts in this draft")}
            checked={included}
            disabled={disabled}
            onChange={choose}
          />
          <p className="text-xs text-mute">
            {t("Only checked facts go to the AI and into this workspace’s run history.")}
          </p>
        </>
      ) : (
        <p className="text-fg2">
          {t("Save public details like opening hours to reuse in replies from this account.")}
        </p>
      )}
      {editing && owner && (
        <EditFacts
          id={id}
          initial={editing}
          close={() => edit(undefined)}
          saved={() => {
            choose(false);
            refresh();
            edit(undefined);
          }}
        />
      )}
    </div>
  );
}

function EditFacts({
  id,
  initial,
  close,
  saved,
}: {
  id: string;
  initial: AccountReplyFacts;
  close: () => void;
  saved: () => void;
}) {
  const [text, write] = useState(initial.facts.join("\n"));
  const save = useAction("inbox.save_reply_facts", { quiet: true, onSuccess: saved });
  const facts = text
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
  const invalid = facts.length > 32 || facts.some((s) => Array.from(s).length > 500);
  return (
    <Dialog
      open
      title={t("Reply facts for {account}", { account: initial.account })}
      onOpenChange={(open) => {
        if (!open && !save.isPending) close();
      }}
    >
      <div className="flex flex-col gap-4">
        <p className="text-sm text-fg2">
          {t(
            "Everyone who can draft replies here can see these facts across this account’s conversations. Only the owner can change them.",
          )}
        </p>
        <p className="text-sm text-fg2">
          {t(
            "Use public business details only. Leave out customer details, passwords and codes. Removing a fact won’t change earlier drafts or their history.",
          )}
        </p>
        <Field label={t("One fact per line")}>
          <Textarea
            rows={6}
            value={text}
            disabled={save.isPending}
            maxLength={32032}
            onChange={(e) => write(e.target.value)}
            placeholder={t("Weekday classes start at 5 pm.")}
          />
        </Field>
        <p role={invalid ? "alert" : undefined} className="text-sm text-fg2">
          {t("Up to 32 lines, 500 characters per line. Delete a line to remove it.")}
        </p>
        {save.error && <ErrorNote error={save.error} />}
        <div className="flex flex-wrap justify-end gap-2">
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            disabled={invalid || initial.facts.join("\n") === facts.join("\n")}
            busy={save.isPending}
            onClick={() => save.mutate({ thread_id: id, expected: initial.revision, facts })}
          >
            {facts.length ? t("Save reply facts") : t("Remove all reply facts")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

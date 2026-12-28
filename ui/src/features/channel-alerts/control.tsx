import { useQuery } from "@tanstack/react-query";
import { Bell } from "lucide-react";
import { useState } from "react";
import { opQuery, useAction, useEngine, useHasAll, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, IconButton, Waiting } from "@/kit";
import { useCan } from "@/shell/role";

type Mode = "default" | "finished" | "quiet";
type Preference = { mode: Mode; default_quiet: boolean; revision: string };

// Match the engine contract while older checked-in declarations are available.
interface ChannelAlertOperations {
  "conversations.channel_alerts": { input: { id: string }; output: Preference };
  "conversations.set_channel_alerts": {
    input: { id: string; mode: Mode; revision: string };
    output: Preference;
  };
}
declare module "@/contracts" {
  interface Ops extends ChannelAlertOperations {}
}

const read = "conversations.channel_alerts";
const write = "conversations.set_channel_alerts";

export function ChannelAlerts({ id }: { id: string }) {
  const [open, setOpen] = useState(false);
  const supported = useHasAll([read, write]);
  const can = useCan();
  if (!supported || !can(read) || !can(write)) return null;
  return (
    <>
      <IconButton icon={Bell} label={t("Channel alerts")} onClick={() => setOpen(true)} />
      {open && <AlertDialog id={id} close={() => setOpen(false)} />}
    </>
  );
}

function AlertDialog({ id, close }: { id: string; close: () => void }) {
  const query = useQuery({
    ...opQuery(useEngine(), useWorkspace().id, read, { id }, ["devices", "workspaces"]),
    refetchOnMount: "always",
  });
  const save = useAction(write, { quiet: true, onSuccess: close });
  const current = query.isFetchedAfterMount && !query.error ? query.data : undefined;
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !save.isPending && close()}
      title={t("Channel alerts")}
      about={t(
        "Your choice applies to this channel and its discussions. Requests for help or review still appear.",
      )}
    >
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : current ? (
        <AlertForm
          key={current.revision}
          initial={current}
          busy={save.isPending || query.isFetching}
          disabled={save.error?.code === "conflict"}
          close={close}
          save={(mode) => save.mutate({ id, mode, revision: current.revision })}
        />
      ) : (
        <Waiting />
      )}
      {save.error && (
        <ErrorNote
          error={save.error}
          onRetry={() => {
            save.reset();
            void query.refetch();
          }}
        />
      )}
    </Dialog>
  );
}

export function AlertForm({
  initial,
  busy,
  disabled,
  close,
  save,
}: {
  initial: Preference;
  busy: boolean;
  disabled: boolean;
  close: () => void;
  save: (mode: Mode) => void;
}) {
  const [mode, choose] = useState(initial.mode);
  const options = [
    ["default", t("Follow the channel default")],
    ["finished", t("Notify me when replies finish")],
    ["quiet", t("Mute my finished reply alerts")],
  ] as const;
  return (
    <form
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (!busy && !disabled && mode !== initial.mode) save(mode);
      }}
    >
      <fieldset disabled={busy || disabled} className="space-y-2">
        <legend className="mb-2 text-sm font-medium">{t("Your finished reply alerts")}</legend>
        {options.map(([value, label]) => (
          <label key={value} className="flex items-center gap-2 text-sm">
            <input
              type="radio"
              name="channel-alerts"
              checked={mode === value}
              onChange={() => choose(value)}
            />
            {label}
          </label>
        ))}
      </fieldset>
      <p className="text-sm text-mute">
        <ChannelAlertDefaultState quiet={initial.default_quiet} />
      </p>
      <div className="flex justify-end gap-2">
        <Button type="button" disabled={busy} onClick={close}>
          {t("Cancel")}
        </Button>
        <Button type="submit" kind="primary" busy={busy} disabled={disabled || mode === initial.mode}>
          {t("Save")}
        </Button>
      </div>
    </form>
  );
}

export function ChannelAlertDefaultState({ quiet }: { quiet: boolean }) {
  return quiet
    ? t("The channel default mutes finished reply alerts.")
    : t("The channel default sends finished reply alerts.");
}

export function ChannelAlertDefault({ quiet, change }: { quiet: boolean; change: (quiet: boolean) => void }) {
  return (
    <div className="space-y-1">
      <Checkbox label={t("Mute alerts for finished replies")} checked={quiet} onChange={change} />
      <p className="text-xs text-fg2">
        {t("This default applies to readers who follow the channel setting.")}
      </p>
    </div>
  );
}

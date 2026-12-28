import { type ReactNode, useState } from "react";
import type { ChannelSettings } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { ChannelAlertDefault } from "@/features/channel-alerts/control";
import { Button, Checkbox, ErrorNote, Field, Input } from "@/kit";
import { t } from "@/i18n";
import { useCan } from "@/shell/role";
import { ChannelPictureField, ChannelPurposeField, useChannelPicture } from "./channel-metadata-fields";

export type TeamChatSettings = ChannelSettings & {
  active_limit?: number | null;
  handoff_limit?: number | null;
  automatic_routing?: boolean | null;
};

export function EditChannelSettings({
  initial,
  current,
  refreshing,
  reload,
  close,
  onSaved = close,
  children,
}: {
  initial: TeamChatSettings;
  current?: TeamChatSettings;
  refreshing?: boolean;
  reload?: () => void;
  close: () => void;
  onSaved?: (settings: TeamChatSettings) => void;
  children: (fields: ReactNode, actions: ReactNode) => ReactNode;
}) {
  const [value, change] = useState(initial);
  const picture = useChannelPicture(initial.picture);
  const [path, browse] = useState(initial.folder);
  const [active, setActive] = useState(String(initial.active_limit ?? ""));
  const [handoffs, setHandoffs] = useState(String(initial.handoff_limit ?? ""));
  const limits = initial.active_limit != null && initial.handoff_limit != null;
  const activeLimit = Number(active);
  const handoffLimit = Number(handoffs);
  const valid =
    /^\d+$/.test(active) &&
    activeLimit >= 1 &&
    activeLimit <= 16 &&
    /^\d+$/.test(handoffs) &&
    handoffLimit <= 32;
  const can = useCan();
  const folders = useOp("files.list", { path: path || null }, { enabled: can("files.list") });
  const save = useAction("conversations.set_channel", { quiet: true });
  const changed = current !== undefined && current.revision !== initial.revision;
  const conflict = changed || save.error?.code === "conflict";
  const blocked = picture.busy || picture.error || refreshing || conflict || (limits && !valid);
  const saveSettings = () => {
    if (blocked || save.isPending) return;
    const reviewed = limits ? { ...value, active_limit: activeLimit, handoff_limit: handoffLimit } : value;
    save.mutate({ ...reviewed, picture: picture.pixels }, { onSuccess: onSaved });
  };
  const actions = (
    <>
      <Button onClick={close}>{t("Cancel")}</Button>
      <Button kind="primary" disabled={blocked} busy={save.isPending} onClick={saveSettings}>
        {t("Save")}
      </Button>
    </>
  );
  return children(
    <>
      <div className="space-y-4">
        <ChannelPurposeField value={value.purpose} change={(purpose) => change({ ...value, purpose })} />
        {value.automatic_routing != null && (
          <div className="space-y-1">
            <Checkbox
              label={t("Let the lead choose recipients automatically")}
              checked={value.automatic_routing}
              onChange={(automatic_routing) => change({ ...value, automatic_routing })}
            />
            <p className="text-xs text-fg2">
              {t(
                "For new unaddressed requests, the lead’s AI reads the request text and team roles. This adds one AI request and may cost money. Each chosen agent answers in a separate task.",
              )}
            </p>
          </div>
        )}
        {limits && (
          <div className="space-y-3">
            <Field
              label={t("Active assignments at once")}
              hint={t("Choose 1 to 16. Lowering this lets active work finish.")}
            >
              <Input
                type="number"
                min={1}
                max={16}
                step={1}
                value={active}
                onChange={(e) => setActive(e.target.value)}
              />
            </Field>
            <Field
              label={t("Automatic handoffs per request")}
              hint={
                value.automatic_routing
                  ? t(
                      "Choose 0 to 32. This also limits the lead’s choices. Set 0 to pause automatic routing.",
                    )
                  : t("Choose 0 to 32. At the limit, the owner can continue the handoff from the queue.")
              }
            >
              <Input
                type="number"
                min={0}
                max={32}
                step={1}
                value={handoffs}
                onChange={(e) => setHandoffs(e.target.value)}
              />
            </Field>
          </div>
        )}
        <ChannelPictureField picture={picture} />
        {can("files.list") && (
          <section className="space-y-2">
            <p className="text-sm wrap-anywhere">
              {t("Folder shortcut")} · {value.folder || t("None")}
            </p>
            <div className="flex flex-wrap gap-2">
              {value.folder && (
                <Button size="sm" onClick={() => change({ ...value, folder: "" })}>
                  {t("Remove shortcut")}
                </Button>
              )}
              {path && (
                <Button size="sm" onClick={() => browse(path.split("/").slice(0, -1).join("/"))}>
                  {t("Up one folder")}
                </Button>
              )}
              {path && folders.data && !folders.error && (
                <Button size="sm" onClick={() => change({ ...value, folder: path })}>
                  {t("Use this folder")}
                </Button>
              )}
            </div>
            <p className="text-xs text-mute wrap-anywhere">{path || t("Workspace files")}</p>
            {folders.error ? (
              <ErrorNote error={folders.error} />
            ) : (
              <div className="max-h-36 overflow-y-auto">
                {folders.data
                  ?.filter((e) => e.kind === "folder")
                  .map((e) => (
                    <button
                      key={e.path}
                      className="block w-full rounded px-2 py-2 text-left text-sm hover:bg-hover wrap-anywhere"
                      onClick={() => browse(e.path)}
                    >
                      {e.name}
                    </button>
                  ))}
              </div>
            )}
          </section>
        )}
        <ChannelAlertDefault quiet={value.quiet} change={(quiet) => change({ ...value, quiet })} />
      </div>
      {conflict && reload ? (
        <ErrorNote
          error={{ message: t("Team chat settings changed. Reload them before saving.") }}
          action={
            <Button size="sm" busy={refreshing} onClick={reload}>
              {t("Discard edits and reload")}
            </Button>
          }
        />
      ) : save.error ? (
        <ErrorNote error={save.error} />
      ) : null}
    </>,
    actions,
  );
}

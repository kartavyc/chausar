import { useState } from "react";
import { type Agent, useAction, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, avatarColours, cx, toast } from "@/kit";
import { palettePattern } from "@/kit/palette";
import { Face } from "./use-agents";
import { ReplyTint } from "./reply-tint";

export function ReplyColour({ agent }: { agent: Agent }) {
  const schema = useOperations().data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const [editing, edit] = useState<string | null>(null);
  if (!schema?.properties?.expected_chat_color) return null;
  const chosen = agent.chat_color;
  return (
    <div>
      <Button size="sm" onClick={() => edit(chosen ?? "")}>
        <span
          aria-hidden
          className="size-3.5 rounded-full border border-line-strong bg-surface"
          style={{ backgroundColor: chosen && palettePattern.test(chosen) ? chosen : undefined }}
        />
        {t("Reply colour")}
        <span className="font-normal text-mute">{chosen?.toUpperCase() || t("Default")}</span>
      </Button>
      {editing !== null && <Edit agent={agent} before={editing} close={() => edit(null)} />}
    </div>
  );
}

function Edit({ agent, before, close }: { agent: Agent; before: string; close: () => void }) {
  const update = useAction("agents.update", { quiet: true });
  const [value, set] = useState(before);
  const chosen = value.trim().toLowerCase();
  const valid = !chosen || palettePattern.test(chosen);
  const changed = (agent.chat_color ?? "") !== before;
  const disabled = !valid || changed || chosen === before.toLowerCase();
  function submit() {
    if (disabled || update.isPending) return;
    update.mutate(
      { id: agent.id, chat_color: chosen, expected_chat_color: before },
      {
        onSuccess: () => {
          close();
          toast(t("Saved"));
        },
      },
    );
  }
  return (
    <Dialog
      open
      width="sm"
      title={t("Reply colour")}
      about={t(
        "Everyone in this workspace will see this tint on the agent’s replies. Its picture stays the same.",
      )}
      onOpenChange={(open) => {
        if (!open && !update.isPending) close();
      }}
      actions={
        <>
          <Button disabled={update.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" disabled={disabled} busy={update.isPending} onClick={submit}>
            {t("Save colour")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex items-start gap-2 rounded-xl border border-line bg-surface p-3">
          <Face agent={agent} />
          <div className="min-w-0 flex-1">
            <div className="mb-1 flex items-center gap-2">
              <strong className="truncate">{agent.name}</strong>
              <span className="text-xs text-mute">{t("Preview")}</span>
            </div>
            <ReplyTint color={chosen}>{t("I can turn these notes into a draft for you.")}</ReplyTint>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1">
          <Button size="sm" aria-pressed={!chosen} onClick={() => set("")}>
            {t("Default")}
          </Button>
          {[...avatarColours, { name: "Amber", hex: "#cf7719" }, { name: "Rose", hex: "#cb467a" }].map(
            ({ hex, name }) => (
              <button
                key={hex}
                type="button"
                className={cx(
                  "grid size-9 place-items-center rounded-full border-2 p-1",
                  chosen === hex ? "border-fg" : "border-transparent hover:border-field",
                )}
                aria-label={t(name)}
                aria-pressed={chosen === hex}
                title={t(name)}
                onClick={() => set(hex)}
              >
                <span className="size-full rounded-full" style={{ backgroundColor: hex }} />
              </button>
            ),
          )}
        </div>
        <div className="flex items-start gap-3">
          <Field
            className="min-w-0 flex-1"
            label={t("Colour code")}
            error={!valid ? t("Use a colour like #3366ff.") : undefined}
          >
            <Input
              value={value}
              spellCheck={false}
              autoComplete="off"
              placeholder={t("Default")}
              onChange={(e) => set(e.currentTarget.value)}
            />
          </Field>
          <input
            type="color"
            aria-label={t("Pick a colour")}
            className="mt-6 size-10 cursor-pointer rounded-md border border-line bg-surface p-1"
            value={valid && chosen ? chosen : "#2f5bd3"}
            onChange={(e) => set(e.currentTarget.value)}
          />
        </div>
        {changed ? (
          <p className="text-sm text-fail" role="alert">
            {t("The reply colour changed. Open it again before saving.")}
          </p>
        ) : (
          update.error && <ErrorNote error={update.error} />
        )}
      </div>
    </Dialog>
  );
}

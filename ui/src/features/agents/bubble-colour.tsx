import { type ReactNode, useState } from "react";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, avatarColours, cx } from "@/kit";
import { palettePattern } from "@/kit/palette";
import { ReplyTint } from "./reply-tint";

export function BubbleColourButton({
  chosen,
  label,
  open,
}: {
  chosen?: string | null;
  label: string;
  open: () => void;
}) {
  return (
    <Button size="sm" onClick={open}>
      <span
        aria-hidden
        className="size-3.5 rounded-full border border-line-strong bg-surface"
        style={{ backgroundColor: chosen && palettePattern.test(chosen) ? chosen : undefined }}
      />
      {label}
      <span className="font-normal text-mute">{chosen?.toUpperCase() || t("Default")}</span>
    </Button>
  );
}

export function BubbleColourEditor({
  before,
  title,
  about,
  avatar,
  name,
  example,
  stale,
  error,
  pending,
  changed,
  save,
  close,
}: {
  before: string;
  title: string;
  about: string;
  avatar: ReactNode;
  name: string;
  example: string;
  stale: string;
  error?: EngineError | null;
  pending: boolean;
  changed: boolean;
  save: (colour: string) => void;
  close: () => void;
}) {
  const [value, set] = useState(before);
  const chosen = value.trim().toLowerCase();
  const valid = !chosen || palettePattern.test(chosen);
  const disabled = !valid || changed || chosen === before.toLowerCase();
  const submit = () => {
    if (!disabled && !pending) save(chosen);
  };
  return (
    <Dialog
      open
      width="sm"
      title={title}
      about={about}
      onOpenChange={(open) => {
        if (!open && !pending) close();
      }}
      actions={
        <>
          <Button disabled={pending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" disabled={disabled} busy={pending} onClick={submit}>
            {t("Save colour")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex items-start gap-2 rounded-xl border border-line bg-surface p-3">
          {avatar}
          <div className="min-w-0 flex-1">
            <div className="mb-1 flex items-center gap-2">
              <strong className="truncate">{name}</strong>
              <span className="text-xs text-mute">{t("Preview")}</span>
            </div>
            <ReplyTint color={chosen}>{example}</ReplyTint>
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
            {stale}
          </p>
        ) : (
          error && <ErrorNote error={error} />
        )}
      </div>
    </Dialog>
  );
}

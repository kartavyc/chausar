import { useMemo, useState } from "react";
import { centre, localPicture, pictureUrl, saveCrop } from "@/features/agents/portrait-pixels";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";

export function ChannelPurposeField({
  value,
  change,
  optional,
  disabled,
}: {
  value: string;
  change: (value: string) => void;
  optional?: boolean;
  disabled?: boolean;
}) {
  return (
    <Field label={t("Purpose")} optional={optional}>
      <Input maxLength={280} value={value} disabled={disabled} onChange={(e) => change(e.target.value)} />
    </Field>
  );
}

export function ChannelPicture({ pixels }: { pixels?: string | null }) {
  const url = useMemo(() => pixels && pictureUrl(pixels), [pixels]);
  return url ? <img className="size-7 shrink-0 rounded-lg" src={url} alt="" /> : null;
}

export function useChannelPicture(initial?: string | null) {
  const [pixels, setPixels] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, failed] = useState(false);
  const choose = async (file: File) => {
    setBusy(true);
    failed(false);
    try {
      const bitmap = await localPicture(file);
      if (!bitmap) throw Error();
      try {
        const picture = saveCrop(bitmap, centre);
        if (!picture) throw Error();
        setPixels(picture);
      } finally {
        bitmap.close();
      }
    } catch {
      failed(true);
    } finally {
      setBusy(false);
    }
  };
  const remove = () => {
    failed(false);
    setPixels(null);
  };
  return { pixels, busy, error, choose, remove };
}

export function ChannelPictureField({
  picture,
  optional,
  disabled,
}: {
  picture: ReturnType<typeof useChannelPicture>;
  optional?: boolean;
  disabled?: boolean;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      <ChannelPicture pixels={picture.pixels} />
      <label className="min-w-0 text-sm">
        {t("Team picture")}
        {optional && <span className="text-mute"> {t("(optional)")}</span>}
        <input
          className="block w-full max-w-60"
          type="file"
          accept="image/png,image/jpeg,image/webp"
          disabled={disabled || picture.busy}
          onChange={(e) => {
            const file = e.target.files?.[0];
            if (file) void picture.choose(file);
            e.target.value = "";
          }}
        />
      </label>
      {(picture.pixels || (optional && picture.error)) && (
        <Button size="sm" disabled={disabled || picture.busy} onClick={picture.remove}>
          {t("Remove picture")}
        </Button>
      )}
      {picture.error && (
        <p role="alert">{t("Choose a readable picture up to 24 megapixels and 8,192 pixels per side.")}</p>
      )}
    </div>
  );
}

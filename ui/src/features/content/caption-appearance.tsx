import type { CaptionStyle } from "@/contracts";
import { t } from "@/i18n";
import { Checkbox, Field, Segmented, Select } from "@/kit";

export function Appearance({
  burn,
  setBurn,
  style,
  look,
}: {
  burn: boolean;
  setBurn: (on: boolean) => void;
  style: CaptionStyle;
  look: (s: CaptionStyle) => void;
}) {
  const bold = style.look === "bold";
  const size = style.size ?? (bold ? 76 : 54);
  return (
    <div className="space-y-2 border-t border-line pt-2">
      <Segmented
        label={t("Caption output")}
        value={burn ? "burn" : "file"}
        onChange={(v) => setBurn(v === "burn")}
        options={[
          { value: "burn", label: t("On video") },
          { value: "file", label: t("Separate SRT") },
        ]}
      />
      {burn ? (
        <>
          <div className="grid grid-cols-2 gap-2">
            <Field label={t("Caption look")}>
              <Select
                value={style.look ?? "outline"}
                onChange={(v) => look({ ...style, look: v as CaptionStyle["look"] })}
                options={[
                  { value: "outline", label: t("Outline") },
                  { value: "boxed", label: t("Dark box") },
                  { value: "bold", label: t("Bold capitals") },
                  { value: "brand", label: t("Brand colours") },
                ]}
              />
            </Field>
            <Field label={t("Position")}>
              <Select
                value={style.position ?? (bold ? "middle" : "bottom")}
                onChange={(v) => look({ ...style, position: v })}
                options={[
                  { value: "top", label: t("Top") },
                  { value: "middle", label: t("Middle") },
                  { value: "bottom", label: t("Bottom") },
                ]}
              />
            </Field>
          </div>
          <label className="flex min-w-0 items-center gap-2 text-sm">
            {t("Text size")}
            <input
              aria-label={t("Caption size")}
              className="min-w-0 flex-1 accent-current"
              type="range"
              min={24}
              max={110}
              value={size}
              onChange={(e) => look({ ...style, size: Number(e.target.value) })}
            />
            <span className="nums">{size}</span>
          </label>
          {!bold && (
            <Checkbox
              checked={style.uppercase ?? false}
              onChange={(on) => look({ ...style, uppercase: on })}
              label={t("Uppercase")}
            />
          )}
        </>
      ) : (
        <p className="text-sm text-fg2">
          {t("The video stays clear. The exported captions file carries the words and timing.")}
        </p>
      )}
    </div>
  );
}

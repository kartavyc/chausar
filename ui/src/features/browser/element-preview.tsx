import { elementRole, type PickedElement } from "@/features/chat/tab-reference";
import { t } from "@/i18n";
import { Button } from "@/kit";

export function ElementPreview({
  role,
  excerpt,
  share,
  busy,
  previewing,
  preview,
  toggle,
}: {
  role: string;
  excerpt: PickedElement["excerpt"];
  share: boolean;
  busy: boolean;
  previewing: boolean;
  preview: () => void;
  toggle: (share: true | undefined) => void;
}) {
  return excerpt ? (
    <div className="grid min-w-0 gap-1 rounded-md border border-line p-2 wrap-anywhere">
      <p className="font-medium">{elementRole(role)}</p>
      <p dir="auto">{excerpt.text}</p>
      {excerpt.nearby && (
        <p className="whitespace-pre-line text-fg2" dir="auto">
          {excerpt.nearby}
        </p>
      )}
      <label className="flex items-start gap-2 pt-1">
        <input
          type="checkbox"
          checked={share}
          disabled={busy}
          onChange={(e) => toggle(e.target.checked ? true : undefined)}
        />
        {t("Include this text when I send")}
      </label>
    </div>
  ) : (
    <Button size="sm" disabled={busy} busy={previewing} onClick={preview}>
      {t("Preview page text")}
    </Button>
  );
}

import { t } from "@/i18n";
import { Button, Input, toast } from "@/kit";

export function Credential({ label, action, value }: { label: string; action: string; value: string }) {
  return (
    <div className="flex items-center gap-2">
      <Input
        readOnly
        aria-label={label}
        value={value}
        onFocus={(e) => e.currentTarget.select()}
        className="min-w-0 flex-1 font-mono"
      />
      <Button
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(value);
            toast(t("{field} copied", { field: label }));
          } catch {
            toast(t("Select the text and copy it manually."));
          }
        }}
      >
        {action}
      </Button>
    </div>
  );
}

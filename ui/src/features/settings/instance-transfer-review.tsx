import type { InstanceApplied, InstanceGuidance } from "@/contracts";
import { t, tn } from "@/i18n";

export function GuidanceText({ guidance }: { guidance: InstanceGuidance }) {
  return (
    <dl className="grid gap-2 border-l-2 border-line pl-3 text-sm">
      {[
        [t("Server instructions"), guidance.instructions],
        [t("Server reply style"), guidance.personality],
      ].map(
        ([label, text]) =>
          text && (
            <div key={label}>
              <dt className="font-medium">{label}</dt>
              <dd dir="auto" className="whitespace-pre-wrap wrap-anywhere">
                {text}
              </dd>
            </div>
          ),
      )}
    </dl>
  );
}

export function delivery(join: boolean) {
  return join
    ? t("For all workspaces, let busy agents read new messages right away")
    : t("For all workspaces, hold new messages until the next reply");
}

function settingName(name: string) {
  if (name === "messages.delivery_default") return t("Messages while an agent is working");
  return name === "agents.server_guidance" ? t("Server instructions and style") : name;
}

export function Names({ label, names }: { label: string; names: string[] }) {
  return names.length > 0 ? (
    <p className="text-sm wrap-anywhere text-fg2">
      {t("{label} · {names}", { label, names: names.join(", ") })}
    </p>
  ) : null;
}

export function Skipped({ count }: { count: number }) {
  return count > 0 ? (
    <p className="text-sm text-fg2">{tn(count, "1 item was skipped.", "{n} items were skipped.")}</p>
  ) : null;
}

export function ImportedNames({ result }: { result: InstanceApplied }) {
  return (
    <>
      <Names label={t("Agents added")} names={result.agents} />
      <Names label={t("Skills added")} names={result.skills} />
      <Names label={t("Paused routines added")} names={result.routines ?? []} />
      <Names label={t("Settings added")} names={result.settings.map(settingName)} />
    </>
  );
}

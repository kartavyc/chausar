import type { Approval, WriteIn } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";

// The owner review contains the draft twice (input and shown), plus an
// optional private note. Only the destination and size belong on screen.
export function ReplyFile({ approval: a }: { approval: Approval }) {
  if (a.state !== "pending") return null;
  const { path, note } = a.input as WriteIn;
  const where = a.facts.shown?.find((row) => !row.written && row.label === "Where");
  const file = where?.text ?? path;
  const written = a.facts.shown?.find((row) => !row.written && row.label === "Written" && row.digest);
  const size = written?.text.startsWith(file + ", ") ? written.text.slice(file.length + 2) : "";
  const bytes = /^(\d+) bytes$/.exec(size);
  const unit = bytes ? t("{n} bytes", { n: bytes[1]! }) : /^\d+(?:\.\d+)? (KB|MB)$/.test(size) ? size : null;
  return (
    <div className="space-y-2">
      <p className="font-medium">
        <bdi className="whitespace-pre-wrap wrap-anywhere">{where?.display ?? file}</bdi>
        {unit && <span className="text-sm text-fg2"> · {unit}</span>}
      </p>
      {where?.warning && <p className="text-sm text-wait-strong">{said(where.warning)}</p>}
      <p>
        {t(
          "This new file stays private until the reply succeeds. Then it’s attached to the chat and saved in the workspace, where people with file access can open it.",
        )}
      </p>
      {note?.trim() && <p>{t("A note will be saved with this version.")}</p>}
      <p className="text-sm text-fg2">
        {t("Only this version is allowed, once. To change it, decline and ask the agent again.")}
      </p>
    </div>
  );
}

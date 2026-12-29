import { useState } from "react";
import type { WebRoutineDraft } from "@/contracts";
import { type Output, useCall, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Textarea } from "@/kit";

type Result = Output<"routines.webhook_preview">;

export function previewMessage(result: Result, draft: WebRoutineDraft) {
  switch (result.status) {
    case "match":
      return t("This example matches. No routine ran.");
    case "missing":
      return t("No match. The field {field} is missing.", { field: draft.only![result.index]!.path });
    case "different":
      return t("No match. Check the value and type of {field}.", { field: draft.only![result.index]!.path });
    case "invalid_json":
      return t("Check the JSON or restore the example.");
    case "invalid_filters":
      return t("Edit the routine and check each filter.");
  }
}

/** The parent mounts a new preview on each version. Never cache the body or send it to the hook. */
export function WebhookPreview({ draft, example }: { draft: WebRoutineDraft; example: string }) {
  const supported = useHas("routines.webhook_preview");
  const call = useCall();
  const [body, setBody] = useState(example);
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  if (!supported) return null;

  function edit(text: string) {
    setMessage("");
    setBody(text);
  }
  async function test() {
    setBusy(true);
    setMessage("");
    try {
      const result = await call("routines.webhook_preview", {
        check: draft.check,
        only: draft.only ?? [],
        example: body,
      });
      setMessage(previewMessage(result, draft));
    } catch {
      setMessage(t("Could not check this example. Try a smaller, fictional event."));
    } finally {
      setBusy(false);
    }
  }
  return (
    <details className="text-sm">
      <summary className="cursor-pointer font-medium">{t("Try the filters")}</summary>
      <div className="mt-2 flex flex-col gap-2">
        <p className="text-mute">
          {t(
            "Use made-up details only. Chausar checks the filters without checking a signature or starting the routine.",
          )}
        </p>
        <Field label={t("Example event (JSON)")}>
          <Textarea
            className="min-h-36 font-mono"
            autoComplete="off"
            spellCheck={false}
            readOnly={busy}
            rows={6}
            maxRows={10}
            value={body}
            onChange={(e) => edit(e.target.value)}
          />
        </Field>
        <div className="flex flex-wrap gap-2">
          <Button busy={busy} disabled={!body.trim()} onClick={test}>
            {t("Check example")}
          </Button>
          {body !== example && (
            <Button disabled={busy} onClick={() => edit(example)}>
              {t("Restore example")}
            </Button>
          )}
        </div>
        <p role="status" className="break-words">
          {message}
        </p>
      </div>
    </details>
  );
}

import type { InboxMessage, SendInput, SendResult } from "@/contracts";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";

// A lost connection can reach the UI before the engine's receipt event. Never
// infer success or failure from matching words, even after a refresh.
export function deliveryReview(
  messages: InboxMessage[],
  input?: SendInput,
  result?: SendResult,
  error?: EngineError | null,
) {
  const pending = messages.filter((m) => m.direction === "out" && m.delivery === "uncertain");
  const unknown =
    (error && ["uncertain", "timeout", "internal", "cancelled"].includes(error.code)) ||
    result?.state === "uncertain";
  const receipt = error?.get("receipt_id") ?? result?.message.receipt_id;
  const id = result?.message.id ?? input?.draft_id;
  const found =
    unknown &&
    messages.find(
      (m) =>
        m.direction === "out" &&
        (receipt ? m.receipt_id === receipt : m.id === id) &&
        m.delivery &&
        !["draft", "sending"].includes(m.delivery),
    );
  const missing = !!unknown && !found;
  const matches = (text: string) =>
    !!text.trim() &&
    (pending.some((m) => m.text.trim() === text.trim()) || (missing && input?.text?.trim() === text.trim()));
  return {
    missing,
    receipt,
    uncertain: missing || pending.length > 0,
    matches,
    failure: unknown ? undefined : error,
  };
}

export function checkBeforeRepeating(email: boolean) {
  return email
    ? t("This matches the email above. Check Sent before repeating it.")
    : t("This reply may have been sent. Check the original conversation before writing again.");
}

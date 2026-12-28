import { EngineError } from "@/engine";
import { t } from "@/i18n";
import { readHistory } from "./history-reader";

export async function readExport(file: File, format: "auto" | "grok", signal: AbortSignal) {
  if (file.size > 16 * 1024 * 1024) throw new Error(t("Choose an export under 16 MB."));
  const empty = () =>
    new Error(
      format === "grok"
        ? t("No messages to import. Choose a file containing one Grok session replay.")
        : t("No messages to import. Choose a ChatGPT, Codex, Claude or Grok export."),
    );
  const bytes = await file.arrayBuffer().catch(() => {
    throw new Error(t("This chat file could not be read."));
  });
  signal.throwIfAborted();
  let chats;
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    chats = readHistory(file.name, text, format);
    if (!chats.length && format === "auto") chats = readHistory(file.name, text, "grok");
  } catch {
    throw empty();
  }
  if (!chats.length) throw empty();
  const hash = await globalThis.crypto?.subtle?.digest("SHA-256", bytes).catch(() => undefined);
  if (!hash) throw new Error(t("This device could not check the chat file for duplicates."));
  return { chats, digest: Array.from(new Uint8Array(hash), (n) => n.toString(16).padStart(2, "0")).join("") };
}

type Receipt = "saved" | "unconfirmed";
const receipts = new Map<string, Receipt>();
const receiptPrefix = "chausar.chat-import:";

export function importReceipt(key: string): Receipt | undefined {
  const current = receipts.get(key);
  if (current) return current;
  try {
    const value = sessionStorage.getItem(receiptPrefix + key);
    if (value === "saved" || value === "unconfirmed") return value;
  } catch {
    // This window can still guard retries when storage is unavailable.
  }
}

// Record before sending. A lost reply or interrupted page must never trigger a blind retry.
export function recordImport(key: string, receipt?: Receipt) {
  if (receipt) receipts.set(key, receipt);
  else receipts.delete(key);
  try {
    if (receipt) sessionStorage.setItem(receiptPrefix + key, receipt);
    else sessionStorage.removeItem(receiptPrefix + key);
  } catch {
    // The receipt contains only a file fingerprint, destination identifiers and outcome.
  }
}

export function rejectedImport(error: unknown): error is EngineError {
  return (
    error instanceof EngineError && !["uncertain", "cancelled", "timeout", "internal"].includes(error.code)
  );
}

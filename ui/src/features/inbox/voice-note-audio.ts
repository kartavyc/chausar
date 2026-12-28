import type { VoiceNoteFile } from "@/contracts";
import { EngineError } from "@/engine";
import { t } from "@/i18n";

// The largest file a message keeps.
const MOST = 20 * 1024 * 1024;

function unreadable() {
  return new EngineError({ code: "internal", message: t("This recording could not be opened.") });
}

export function voiceNoteBlob(file: VoiceNoteFile): Blob {
  if (typeof file.base64 !== "string" || file.base64.length > 4 * Math.ceil(MOST / 3)) throw unreadable();
  let raw: string;
  try {
    raw = atob(file.base64);
  } catch {
    throw unreadable();
  }
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  // The type came with the message. Only ever hand the window something it treats as sound.
  return new Blob([bytes], { type: /^audio\/[a-z0-9.+-]+$/i.test(file.mime) ? file.mime : "audio/ogg" });
}

/**
 * One temporary address for one recording. Releasing it stops a fetch on its way, so a late
 * answer makes no address, and lets go of the one already made. It can be opened again.
 */
export function audioLease() {
  let request: AbortController | undefined;
  let url: string | undefined;
  const release = () => {
    request?.abort();
    request = undefined;
    if (url) URL.revokeObjectURL(url);
    url = undefined;
  };
  return {
    release,
    /** `undefined` when it was released, or opened again, before the file arrived. */
    async open(fetch: (signal: AbortSignal) => Promise<VoiceNoteFile>): Promise<string | undefined> {
      release();
      const mine = new AbortController();
      request = mine;
      try {
        const file = await fetch(mine.signal);
        if (mine.signal.aborted) return undefined;
        url = URL.createObjectURL(voiceNoteBlob(file));
        return url;
      } catch (e) {
        if (mine.signal.aborted) return undefined;
        throw e;
      }
    },
  };
}

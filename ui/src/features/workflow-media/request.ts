/**
 * Turns a media step's saved settings into something `content.generate_quote` can price. A setting
 * that an earlier step fills in is only guessed away when the price cannot depend on it; otherwise
 * there is no price to show here.
 */
import type { GenKind, GenerateInput, GenerationProvider } from "@/contracts";

export type Missing =
  | { why: "settings" | "kind" | "no_kind" | "no_words" | "no_provider" | "unknown_provider" | "unsupported" }
  | { why: "filled_later"; setting: "Made by" | "Model name" | "How many" | "Seconds" };

export type MediaRequest =
  | { ask: GenerateInput; provider: GenerationProvider; picked: boolean }
  | ({ ask?: undefined; provider?: GenerationProvider } & Missing);

export const mediaKinds = ["image", "video", "voice", "3d"] as const satisfies readonly GenKind[];
export const mediaKind = (value: unknown) => mediaKinds.find((kind) => kind === value);

export function defaultProvider(kind: GenKind, providers: GenerationProvider[]) {
  return providers.find((p) =>
    kind === "voice" ? p.id === "system_speech" : p.kinds.includes(kind) && p.connected,
  );
}
/** `{{ ... }}` anywhere: the value is only known once the workflow runs. */
export const later = (v: unknown) => typeof v === "string" && (v.includes("{{") || v.includes("{%"));
const blank = (v: unknown) => v === undefined || v === null || v === "";

export function mediaRequest(input: unknown, providers: GenerationProvider[]): MediaRequest {
  if (later(input)) return { why: "settings" };
  const i = (input ?? {}) as Record<string, unknown>;
  if (blank(i.kind)) return { why: "no_kind" };
  const kind = mediaKind(i.kind);
  if (!kind) return { why: "kind" };
  if (later(i.provider)) return { why: "filled_later", setting: "Made by" };
  const picked = i.provider == null;
  // The same choice the engine makes when the step runs.
  const provider = picked ? defaultProvider(kind, providers) : providers.find((p) => p.id === i.provider);
  if (!provider) return { why: picked ? "no_provider" : "unknown_provider" };
  if (!provider.kinds.includes(kind)) return { why: "unsupported" };
  if (provider.paid) {
    if (later(i.model)) return { why: "filled_later", setting: "Model name", provider };
    if (later(i.count)) return { why: "filled_later", setting: "How many", provider };
    if (kind === "video" && later(i.seconds)) return { why: "filled_later", setting: "Seconds", provider };
    // Speech is priced by the character, so words that are not all here have no price.
    if (kind === "voice" && (blank(i.prompt) || later(i.prompt))) return { why: "no_words", provider };
  }
  const known = <T>(v: unknown) => (v == null || later(v) ? null : (v as T));
  const refs = later(i.refs) ? ["chosen_later"] : ((i.refs as string[] | undefined) ?? []);
  const ask: GenerateInput = {
    kind,
    // Only speech is priced by its words, so nothing else re-prices while the prompt is typed.
    prompt: kind === "voice" ? (known<string>(i.prompt) ?? "") : "",
    provider: provider.id,
    model: known<string>(i.model),
    aspect: known<string>(i.aspect),
    seconds: known<number>(i.seconds),
    count: known<number>(i.count),
    // These two do not move the price, but the engine will not price the request without them.
    voice: later(i.voice) ? "chosen_later" : known<string>(i.voice),
    refs,
  };
  return { ask, provider, picked };
}

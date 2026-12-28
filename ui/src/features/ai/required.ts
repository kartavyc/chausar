import type { Agent, Choice } from "@/contracts";

/** What an agent's next work runs on: the owner's one AI for all, then the chat's, then its own. */
export function nextAi(a: Agent, chat?: Choice | null): Choice {
  return a.required_ai ?? chat ?? { provider_id: a.provider_id, model: a.model, effort: a.effort };
}

export const sameAi = (a?: Choice | null, b?: Choice | null) =>
  (a?.provider_id ?? null) === (b?.provider_id ?? null) &&
  (a?.model ?? null) === (b?.model ?? null) &&
  (a?.effort ?? null) === (b?.effort ?? null);

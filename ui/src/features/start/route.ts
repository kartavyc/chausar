import type { Choice, Provider } from "@/contracts";
import { useOp } from "@/engine";
import { isAntigravity, isHermes, isOpenCode, listedModel, offersAcpModels } from "./opencode";

/** Whether an answered connection has a route for a first chat. The sole
 * connected account can be implicit, but a catalogue test must never fall
 * through to the program's own (possibly paid) current model. */
export function hasRoute(p: Provider, saved?: Choice | null): boolean {
  if (saved && saved.provider_id !== p.id) return false;
  const model = saved?.model;
  if (offersAcpModels(p) || isAntigravity(p)) {
    return model !== "default" && !!listedModel(p, model);
  }
  if (isOpenCode(p) || isHermes(p)) {
    // A program without a catalogue can answer an explicit configured-model test.
    return model == null || model === "default";
  }
  if (model != null) return !!listedModel(p, model) || (!!model.trim() && model === p.manual_model);
  // Codex, Claude Code and other programs can choose their own model.
  if (p.kind === "program" || p.manual_model?.trim()) return true;
  const defaults = p.models.filter((m) => m.is_default);
  return defaults.length === 1 && !!listedModel(p, defaults[0]?.id);
}

// The desktop can receive a new list while the previous account's saved
// model is still in flight. Share the read between the gate and the picker,
// but never let that old response confirm a different connection.
export function useSavedChoice(p: Provider | undefined, enabled: boolean, desktop = false) {
  const revision =
    desktop && p ? JSON.stringify([p.id, p.backup_revision, p.work_revision, p.answered_at]) : undefined;
  return useOp("providers.choices", {}, { enabled, revision });
}

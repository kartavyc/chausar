import type { Provider } from "@/engine";
import { isModelServer } from "@/features/ai/local-models";
import { nextFor } from "@/features/ai/next";
import { t } from "@/i18n";
import { isAntigravity, isHermes, isOpenCode, listedModel } from "./opencode";

type Support = { local: boolean; catalogue: boolean };

function localCandidate(p: Provider) {
  if (!isModelServer(p) || !["use", "test", "model"].includes(nextFor(p) ?? "")) return;
  return p.models.find(
    ({ id, hosted }) =>
      hosted?.revision && hosted.cloud === false && hosted.priced === false && listedModel(p, id),
  );
}

// A missing row can arrive before the host has supplied any instructions.
// Do not offer a setup dialog that can only check again.
export function canGuideOpenCode(p: Provider) {
  if (!isOpenCode(p) || !p.before_connect?.trim()) return false;
  if (p.state !== "not_installed" && nextFor(p) !== "set_up") return true;
  return (
    p.fix?.kind === "install" &&
    (!!p.fix.command?.trim() || (!!p.fix.url && /^https?:\/\//.test(p.fix.url) && URL.canParse(p.fix.url)))
  );
}

/** Recommend a route, never an account or model to use without confirmation. */
export function firstOffer(list: Provider[], support: Support) {
  const usual = list.filter((p) => p.default);
  const saved = usual.length ? usual : list.filter((p) => p.connected);
  if (saved.length) return saved.length === 1 ? saved[0] : undefined;

  const available = list.filter((p) => !p.custom && p.state !== "not_installed");
  // Missing price information is not a promise of free service. Only rank a
  // model that can actually be selected in the built-in local model dialog.
  if (support.local) {
    const local = available.find(localCandidate);
    if (local) return local;
  }
  const programs = available.filter(
    (p) => p.kind === "program" && (p.state === "off" || nextFor(p) === "sign_in"),
  );
  const plan = programs.find((p) => p.id === "codex" || p.id === "claude");
  if (plan) return plan;
  if (support.catalogue) {
    const program = programs.find(canGuideOpenCode) ?? programs.find((p) => isHermes(p) || isAntigravity(p));
    if (program) return program;
  }
  return available.find((p) => p.kind === "api" && p.id === "openai" && nextFor(p) === "key");
}

export function offerText(p: Provider) {
  if (p.state === "not_installed") return t("Set up {name} before connecting.", { name: p.name });
  if (p.kind === "local") {
    const model = localCandidate(p);
    if (model)
      return t("Try {model} in {name} without a key. Check for cloud use and charges before testing.", {
        model: model.name || model.id,
        name: p.name,
      });
    return t("Choose a model already listed by {name}. Check for cloud use and charges before testing.", {
      name: p.name,
    });
  }
  if (isOpenCode(p)) return t("Review access first, then check which models OpenCode offers.");
  if (p.id === "hermes" || p.id === "antigravity")
    return t("Use the models available with your existing account.");
  if (p.kind === "api") {
    // A saved API connection may point to a different operator. Never show a
    // query string, credentials or private path in the welcome screen.
    if (p.base_url && URL.canParse(p.base_url)) {
      const url = new URL(p.base_url);
      if (["https:", "http:"].includes(url.protocol) && url.origin !== "https://api.openai.com")
        return t("Your key and the test go to {origin}. Check who runs this server and what they charge.", {
          origin: url.origin,
        });
    }
    return t("Use an OpenAI API key. You pay for usage separately from ChatGPT.");
  }
  return p.id === "codex"
    ? t("Use a ChatGPT plan that includes Codex. You’ll sign in if needed.")
    : t("Use a Claude plan that includes Claude Code. You’ll sign in if needed.");
}

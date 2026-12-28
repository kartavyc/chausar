import type { Agent, AgentBundle } from "@/contracts";
import { t } from "@/i18n";

const limit = 60;
// Match the engine's SQLite lower(name) comparison.
const nameKey = (name: string) => name.trim().replace(/[A-Z]/g, (letter) => letter.toLowerCase());
const activeNames = (agents: Agent[]) =>
  new Set(agents.filter((agent) => agent.state !== "archived").map((agent) => nameKey(agent.name)));

export function suggestImportNames(bundle: AgentBundle, existing: Agent[]): AgentBundle {
  const taken = activeNames(existing);
  // Keep a later bot's original name available while choosing a suffix.
  const originals = new Set(bundle.agents.map(({ agent }) => nameKey(agent.name ?? "")));
  return {
    ...bundle,
    agents: bundle.agents.map((entry) => {
      const original = entry.agent.name?.trim() ?? "";
      let name = original;
      let number = 2;
      if (taken.has(nameKey(name))) {
        do {
          const suffix = ` ${number++}`;
          name =
            [...original]
              .slice(0, limit - suffix.length)
              .join("")
              .trimEnd() + suffix;
        } while (taken.has(nameKey(name)) || originals.has(nameKey(name)));
      }
      taken.add(nameKey(name));
      return { ...entry, agent: { ...entry.agent, name } };
    }),
  };
}

/** Why a name in the file could not be used as it was: an agent here has it, or the file repeats it. */
export function importNameConflicts(originals: string[], existing: Agent[]): (string | undefined)[] {
  const taken = activeNames(existing);
  const keys = originals.map(nameKey);
  return keys.map((key, i) => {
    if (!key) return;
    if (taken.has(key)) return t("Already used here");
    if (keys.indexOf(key) < i) return t("Repeated in this file");
  });
}

export function importNameErrors(bundle: AgentBundle, existing: Agent[]): (string | undefined)[] {
  const taken = activeNames(existing);
  const keys = bundle.agents.map(({ agent }) => nameKey(agent.name ?? ""));
  return bundle.agents.map(({ agent }, i) => {
    const key = keys[i]!;
    if (!key) return t("Give the agent a name.");
    const name = agent.name ?? "";
    if ([...name.trim()].length > limit) return t("Use a name with up to 60 characters.");
    if (/\p{Cc}/u.test(name)) return t("Use a name on one line.");
    if (taken.has(key) || keys.indexOf(key) !== keys.lastIndexOf(key)) {
      return t("This name is already in use. Choose another name.");
    }
  });
}

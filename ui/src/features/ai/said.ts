/**
 * The engine says in English what an AI program does outside Chausar (`caution`, `before` and the
 * note of `sign_in` in crates/providers/src/acp/health.rs) and why a provider is in its state (the
 * fixed `reason`s of crates/providers/src). These are those sentences, so the person reads them in
 * their own language. Anything else goes through the general `said` of `@/i18n/said`, which leaves
 * what it does not know as the engine said it. These few are put together in Rust from parts and a
 * test message, so the general list cannot recognise them.
 */
import { t } from "@/i18n";
import { said as engine } from "@/i18n/said";

const codexWarning =
  "Use your own personal ChatGPT sign-in. Allow this workspace only if everyone who can start work here may use this account.";
export const antigravityWarning =
  "Antigravity CLI uses a separate Google sign-in for Chausar. Starting a new sign-in removes the previous CLI sign-in, its local history, saved AI choices and business permissions for this connection. Connecting opens an empty session with Google to list your plan’s models. The session may stay in your history. No message is sent until you test a model.";
const antigravityLogin =
  "Run this once in a terminal on the computer running Chausar. Follow Google’s link and enter the code only in that terminal. After the CLI finishes, press Connect.";
const antigravitySetup =
  "Install Google's Antigravity CLI 1.5.3 or later. Set CHAUSAR_ANTIGRAVITY_PATH to the full path of its executable and restart Chausar.";

export const hermesWarning =
  "Connecting starts Hermes with your existing settings and sign-ins. It opens an empty session to list models and may contact your providers. The session may stay in your history. Chausar sends no message until you choose to test a model. Hermes has the same access to files as you do.";

const known = (name: string, test: string) => [
  t("Connecting starts {name} from the ACP registry and sends a test message that may cost money.", { name }),
  t(
    "{name} does the work in a background service of its own, with its own tools, memory and permissions. Chausar cannot limit or see all of what it does there, and it may not ask you first. It does no work for a business until you allow that.",
    { name },
  ),
  t(
    "{name} has tools of its own that Chausar cannot switch off, and it may use them without asking. Chausar keeps it in its work folder, away from your files and sign-ins, and lets it reach only its own service. It does no work for a business until you allow that.",
    { name },
  ),
  t(
    "{name} has tools of its own, and Chausar cannot limit them on this computer. It can open, change and send anything you can, and it may not ask you first. It does no work for a business until you allow that.",
    { name },
  ),
  t(
    'Connecting sends {name} one message: "{test}" Its own background service answers it, the same one you use outside Chausar. That uses a little of its AI plan, and the conversation stays in its history.',
    { name, test },
  ),
  t(
    'Connecting starts {name} and sends it one message: "{test}" Chausar cannot limit it on this computer, so it runs with the same access to your files as you have.',
    { name, test },
  ),
  t("Run this in a terminal and follow its steps. Then press Connect."),
  t(
    "Run this in a terminal and follow its steps. Then press Connect. {name} gets a sign-in of its own for Chausar, and the one you have stays as it is.",
    { name },
  ),
];
/** The same sentences in English, as the engine writes them, to recognise one. */
const english = (name: string, test: string) => [
  `Connecting starts ${name} from the ACP registry and sends a test message that may cost money.`,
  `${name} does the work in a background service of its own, with its own tools, memory and permissions. Chausar cannot limit or see all of what it does there, and it may not ask you first. It does no work for a business until you allow that.`,
  `${name} has tools of its own that Chausar cannot switch off, and it may use them without asking. Chausar keeps it in its work folder, away from your files and sign-ins, and lets it reach only its own service. It does no work for a business until you allow that.`,
  `${name} has tools of its own, and Chausar cannot limit them on this computer. It can open, change and send anything you can, and it may not ask you first. It does no work for a business until you allow that.`,
  `Connecting sends ${name} one message: "${test}" Its own background service answers it, the same one you use outside Chausar. That uses a little of its AI plan, and the conversation stays in its history.`,
  `Connecting starts ${name} and sends it one message: "${test}" Chausar cannot limit it on this computer, so it runs with the same access to your files as you have.`,
  "Run this in a terminal and follow its steps. Then press Connect.",
  `Run this in a terminal and follow its steps. Then press Connect. ${name} gets a sign-in of its own for Chausar, and the one you have stays as it is.`,
];
/** Why a provider is in the state it is in, as the engine words it. Same order in both lists. */
const reasons = (name: string) => [
  t(
    "Codex is installed but not signed in here. Chausar keeps its own Codex sign-in, so its work stays out of your Codex app. It is the same plan and the same limits.",
  ),
  t(
    "Claude Code is installed but not signed in here. Chausar keeps its own Claude Code sign-in, so its work stays out of your Claude Code. It is the same plan and the same limits.",
  ),
  t("{name} is installed but not signed in.", { name }),
  t("{name} is not installed on this computer.", { name }),
  t("{name} is on this computer.", { name }),
  t("{name} is on this computer, but not tried yet.", { name }),
  t("{name} is installed but not running.", { name }),
  t("{name} needs a key.", { name }),
  t("{name} has no models yet.", { name }),
  t("{name} does not list its models.", { name }),
  t("{name} starts, but has not answered anything yet.", { name }),
  t("{name} is signed in, but not tried yet.", { name }),
  t("Codex is signed in, but OpenAI could not be reached."),
  t("Your ChatGPT sign-in has expired."),
  t("This version of Claude Code is too old for Chausar."),
  t("Set up, but not tried yet."),
  t("Signed in, but not tried yet."),
  t("Not checked yet."),
  t("Not tried yet."),
];
const reasonsInEnglish = (name: string) => [
  "Codex is installed but not signed in here. Chausar keeps its own Codex sign-in, so its work stays out of your Codex app. It is the same plan and the same limits.",
  "Claude Code is installed but not signed in here. Chausar keeps its own Claude Code sign-in, so its work stays out of your Claude Code. It is the same plan and the same limits.",
  `${name} is installed but not signed in.`,
  `${name} is not installed on this computer.`,
  `${name} is on this computer.`,
  `${name} is on this computer, but not tried yet.`,
  `${name} is installed but not running.`,
  `${name} needs a key.`,
  `${name} has no models yet.`,
  `${name} does not list its models.`,
  `${name} starts, but has not answered anything yet.`,
  `${name} is signed in, but not tried yet.`,
  "Codex is signed in, but OpenAI could not be reached.",
  "Your ChatGPT sign-in has expired.",
  "This version of Claude Code is too old for Chausar.",
  "Set up, but not tried yet.",
  "Signed in, but not tried yet.",
  "Not checked yet.",
  "Not tried yet.",
];

/** What is sent to test a connection. It is quoted as it is sent, in English. */
const TEST = "This is a connection test. Reply with the single word: ready";

/** What the engine said about this provider, in the person's language where it is one of these. */
export function said(name: string, text: string): string {
  if (text === `${name} is set up, but no model has answered yet.`)
    return t("{name} is set up, but no model has answered yet.", { name });
  if (text === codexWarning) return t(codexWarning);
  if (text === antigravityWarning) return t(antigravityWarning);
  if (text === antigravityLogin) return t(antigravityLogin);
  if (text === antigravitySetup) return t(antigravitySetup);
  if (text === hermesWarning) return t(hermesWarning);
  const i = english(name, TEST).indexOf(text);
  if (i >= 0) return known(name, TEST)[i] ?? text;
  const r = reasonsInEnglish(name).indexOf(text);
  return r < 0 ? engine(text) : (reasons(name)[r] ?? text);
}

import type { Provider } from "@/engine";
import { t } from "@/i18n";

/** What pressing the one button beside a provider does. */
export type Next = "use" | "key" | "sign_in" | "set_up" | "test" | "model" | "check" | "hosts";

/** The next thing to do about a provider, or nothing when it is in use and works. */
export function nextFor(p: Provider): Next | null {
  if (
    p.custom &&
    p.kind === "local" &&
    (p.state === "off" || (p.connected && !p.models.length && p.state !== "ready"))
  )
    return "key";
  if (p.state === "ready") return p.connected ? null : "use";
  // Found but never chosen: choosing it is the whole step, and the engine checks it then.
  // A service that was switched off lost its key then, so it starts with the key again.
  if (!p.connected && p.state === "off") return p.kind === "api" ? "key" : "use";
  if (
    p.kind === "program" &&
    !p.connected &&
    p.before_connect &&
    ["test", "choose_model", "allow_hosts", "check_again"].includes(p.fix?.kind ?? "")
  )
    return "use";
  switch (p.fix?.kind) {
    case "enter_key":
      return "key";
    case "sign_in":
      return "sign_in";
    case "test":
      return "test";
    case "choose_model":
      return "model";
    case "check_again":
      return "check";
    case "allow_hosts":
      return "hosts";
    case "install":
    case "start":
    case "add_model":
      return "set_up";
    default:
      return p.connected ? "check" : "use";
  }
}
export const nextWords = (n: Next): string =>
  ({
    use: t("Use it"),
    key: t("Add key"),
    sign_in: t("Sign in"),
    set_up: t("Set up"),
    test: t("Test it"),
    model: t("Choose a model"),
    check: t("Check again"),
    hosts: t("Allow addresses"),
  })[n];

/** What it costs, which is the first thing to know before choosing. */
export const costWords = (p: Provider, here = true): string =>
  p.kind === "local" && (p.custom || p.base_url)
    ? t("Custom server. Processing and charges depend on its operator.")
    : {
        program: t("Uses the plan or key it is signed in with"),
        api: t("You pay its maker for what is used"),
        local: here
          ? t("Server on this computer. Some models run online or cost money.")
          : t("Server where Chausar runs. Some models run online or cost money."),
      }[p.kind];

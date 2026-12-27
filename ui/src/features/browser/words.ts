import { t } from "@/i18n";

// Never put a raw address, page title, or request to take over in a label.
export function tabSite(tab: { url: string }) {
  try {
    const url = new URL(tab.url);
    if (url.protocol === "http:" || url.protocol === "https:") return url.host;
  } catch {
    /* A blank or still opening page. */
  }
  return "";
}

export function host(url: string) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

type Action = { op?: string; input?: Record<string, unknown> };
const named = (i: Record<string, unknown>) => {
  const target = i.target as { name?: string } | undefined;
  return typeof target?.name === "string" ? target.name.trim() : "";
};
/** One recorded step as a sentence a person would say. */
export function stepWords(a: Action): string {
  const i = a.input ?? {};
  const name = named(i);
  const op = (a.op ?? "").replace("browser.", "");
  const done = op === "send" || op === "publish" || op === "pay" ? String(i.do ?? "click") : op;
  const prefix =
    op === "send" ? t("Sent: ") : op === "publish" ? t("Published: ") : op === "pay" ? t("Paid: ") : "";
  const body = (() => {
    switch (done) {
      case "open":
        return t("Opened {site}", { site: host(String(i.url ?? "")) });
      case "navigate":
        return t("Went to {site}", { site: host(String(i.url ?? "")) });
      case "click":
        return name ? t("Clicked {name}", { name }) : t("Clicked");
      case "type":
        return name ? t("Filled {name}", { name }) : t("Fill a field");
      case "select":
        return name ? t("Chose an option in {name}", { name }) : t("Chose an option");
      case "press":
        return t("Use a key");
      case "scroll":
        return t("Scrolled");
      case "hover":
        return name ? t("Pointed at {name}", { name }) : t("Pointed at something");
      case "upload":
        return name ? t("Chose a file for {name}", { name }) : t("Chose a file");
      case "back":
        return t("Went back");
      case "forward":
        return t("Went forward");
      case "reload":
        return t("Reloaded the page");
      default:
        return t("Did something on the page");
    }
  })();
  return prefix + body;
}

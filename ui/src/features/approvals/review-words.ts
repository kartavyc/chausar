import type { Shown } from "@/contracts";
import { language, t } from "@/i18n";
import { said } from "@/i18n/said";

// Only translate values whose meaning the operation defines. A customer, file,
// prompt or account can literally be named "business", "Pictures" or "Free".
export function kindWord(tool: string, value: string) {
  if (tool === "workspaces.create") {
    if (value === "business") return t("Business");
    if (value === "personal") return t("Personal");
  }
  if (tool === "content.generate") {
    if (value === "image") return t("Image");
    if (value === "video") return t("Video");
    if (value === "voice") return t("Voice");
    if (value === "3d") return t("3D model");
  }
  return value;
}

function browserReview(tool?: string) {
  return tool === "browser.pay" || tool === "browser.send" || tool === "browser.publish";
}

// Browser operations supply this label even though the reason itself is caller input.
export function browserAgentLine(row: Shown, tool?: string) {
  return row.written && browserReview(tool) && row.label === "The agent says";
}

// Only offer a translation of the exact wording in intent::words. This is still
// an unverified statement. Keep the original available and never parse marked text.
export function intentTranslation(row: Shown, tool?: string) {
  if (language() !== "hi" || !browserAgentLine(row, tool) || row.display != null) return;
  const match = /^"([^"\r\n]+)" looks like (paying|publishing|sending something) \("([^"\r\n]+)"\)\.$/.exec(
    row.text,
  );
  if (!match) return;
  const words = { label: match[1]!, word: match[3]! };
  if (!words.label.toLowerCase().includes(words.word)) return;
  if (tool === "browser.pay" && match[2] === "paying")
    return t('"{label}" looks like paying ("{word}").', words);
  // The browser can escalate either action to a payment review on a money page.
  if ((tool === "browser.publish" || tool === "browser.pay") && match[2] === "publishing")
    return t('"{label}" looks like publishing ("{word}").', words);
  if ((tool === "browser.send" || tool === "browser.pay") && match[2] === "sending something")
    return t('"{label}" looks like sending something ("{word}").', words);
}

export function reviewText(row: Shown, tool?: string) {
  if (row.display != null) return row.display;
  const { label, text } = row;
  // The kernel's fallback quotes the key as written. Keep the label quoted
  // and separate, even for a recognized workspace type.
  if (tool === "workspaces.create" && label === "Kind") return kindWord(tool, text);
  if (row.written) return text;
  // The command, file names and any reasons supplied by the agent stay literal.
  if (tool === "terminals.run") {
    if (
      label === "Runs" &&
      [
        "Confined to this workspace's folders and a private temporary folder",
        "Confined to this workspace's folders and a private temporary folder, with the access below",
        "Not confined: this computer cannot confine commands, so it could reach anything you can",
        "As you: it can reach everything you can",
      ].includes(text)
    )
      return t(text);
    if (label === "Reach" && text === "Nothing beyond this workspace's folders; no network") return t(text);
    if (label === "Files it names" && text === "No file the command line names could be found.")
      return t(text);
    if (label === "Folder contents") {
      const count =
        /^(\d+) files, (\d+) bytes in the folder this runs in\. If any file there differs when it starts, nothing starts\.$/.exec(
          text,
        );
      if (count)
        return t(
          "{files} files, {bytes} bytes in the folder this runs in. If any file there differs when it starts, nothing starts.",
          { files: count[1]!, bytes: count[2]! },
        );
    }
  }
  if (browserReview(tool)) {
    if (label === "Before the press" || label === "Where" || (label === "Form fields" && text === "None."))
      return said(text);
  }
  if (tool === "runs.own_tool" && label === "Asked during") return said(text);
  if (label === "Note" || label === "After your yes") return said(text);
  if (label === "From" && text === "No account chosen yet") return t("No account chosen yet");
  if (tool === "content.generate") {
    if (label === "Open paid pictures and videos across this workspace" && text === "No limit set")
      return t("No limit set");
    if (label === "How it is priced") return priceBasis(text);
    if (["It makes", "Price", "The result goes to", "Sent to"].includes(label)) return said(text);
  }
  return text;
}

export function recipientNote(text: string) {
  if (text === "Not in your records") return t("Not in your records");
  if (text === "Cannot tell who it goes to yet") return said(text);
  const matches = /^Matches (\d+) records$/.exec(text);
  return matches ? t("Matches {n} records", { n: matches[1]! }) : text;
}

export function priceBasis(text: string) {
  if (language() !== "hi") return text;
  const price =
    /^(\d+) (picture|character|second)s? at (\$[\d.]+) each, from the provider's published prices \(([\d-]+)\)\.$/.exec(
      text,
    );
  if (price)
    return t("{n} {unit} at {price} each, from the provider’s published prices ({date}).", {
      n: price[1]!,
      unit: price[2] === "picture" ? t("Image") : price[2] === "character" ? t("Character") : t("Second"),
      price: price[3]!,
      date: price[4]!,
    });
  const charge = "The provider charges your account directly.";
  if (text.endsWith(charge)) return said(text.slice(0, -charge.length).trimEnd()) + " " + t(charge);
  return said(text);
}

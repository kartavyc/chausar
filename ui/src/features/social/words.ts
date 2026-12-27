import type { PostProblem, PostView } from "@/contracts";
import type { StateWords } from "@/kit";
import { t } from "@/i18n";
import { clock, full } from "@/kit";

/** How a post's state reads: needs you only when it waits for a person. */
export const POST_STATES: StateWords = {
  draft: ["quiet", "Not said yes to"],
  by_hand: ["quiet", "You post it"],
  ready: ["done", "Will be posted"],
  needs_yes: ["needs", "Needs a new yes"],
  sending: ["working", "Being posted"],
  posted: ["done", "Posted"],
  failed: ["trouble", "Not posted"],
  unknown: ["needs", "Please check"],
  done: ["done", "Posted by hand"],
  cancelled: ["quiet", "Cancelled"],
};

const parts_ = (): Record<string, string> => ({
  "the platform": t("the platform"),
  "the account": t("the account"),
  "the client it is for": t("the client it is for"),
  "the picture or file": t("the picture or file"),
  "the words": t("the words"),
  "the picture's description": t("the picture's description"),
  "the picture's web address": t("the picture's web address"),
  "the time": t("the time"),
  "the lines that must be in it": t("the lines that must be in it"),
  "whether it is an advert or made with AI": t("whether it is an advert or made with AI"),
});
/** The parts of a post that changed, in this language. */
export function parts(list: string[]): string {
  const known = parts_();
  return list.map((p) => known[p] ?? p).join(", ");
}

/** What the screen says about a post that has something to say, in this language. */
export function noteWords(p: Pick<PostView, "note" | "note_code" | "note_data">): string | null {
  const data = (p.note_data ?? {}) as { changed?: string[]; reason?: string };
  switch (p.note_code) {
    case "yes_voided":
      return t(
        "Your yes no longer holds: {what} changed after you said yes. Look at it again and say yes again.",
        {
          what: parts(data.changed ?? []),
        },
      );
    case "arrived":
      return t("It arrived from another engine, so the yes does not count here. Say yes again.");
    case "not_posted":
      return t("You looked and it is not up. It is posted only after you say yes again.");
    case "unknown":
      return t(
        "We cannot tell whether it is up: the answer did not come back. It will not be posted again by itself. Look at the account, then say what you found, or ask Chausar to look for it.",
      );
    case "not_found":
      return t(
        "Chausar looked at the account's latest posts and did not find it. That does not prove it is not there: a platform can be slow to show a post. Look at the account yourself, then say what you found.",
      );
    case "refused":
      return t("It was not posted: {why}", { why: data.reason ?? "" });
    case "refused_rules":
      return t(
        "It was not posted, because it breaks a rule that is checked at the moment of posting. See below.",
      );
    case "no_account":
      return t("It has no account, so it was not posted. It is on the list to post by hand.");
    case "file_changed":
      return t("The picture changed after you said yes, so it was not posted. Say yes again to the new one.");
    default:
      return p.note ?? null;
  }
}

/** One thing that stops a post, in this language. */
export function problemWords(p: PostProblem): string {
  switch (p.code) {
    case "empty":
      return t("It has no words and no picture.");
    case "advert":
      return t("It is an advert, so the words must say so, for example with #ad or Paid partnership.");
    case "ai":
      return t("The picture was made with AI, so the words must say so, for example “Made with AI”.");
    case "line":
      return t("The client's line “{line}” is not in the words.", { line: p.detail ?? "" });
    case "alt":
      return t("The picture has no description for people who cannot see it.");
    case "facebook_type":
      return t("A Facebook Page takes a JPEG, PNG, GIF, BMP or TIFF picture.");
    case "facebook_size":
      return t("A Facebook picture can be at most 10 MB.");
    case "instagram_type":
      return t("Instagram takes a JPEG picture here.");
    case "instagram_picture":
      return t("An Instagram post needs a picture.");
    case "instagram_https":
      return t("The picture's web address must start with https://.");
    case "instagram_public":
      return t(
        "Instagram only takes a picture from a public web address, and this computer has none. Put the picture on your own website and give its address, or post it by hand.",
      );
    default:
      return p.text;
  }
}

/** What each platform says about itself, in this language. */
export function channelWords(id: string): { says: string; needs: string } {
  switch (id) {
    case "facebook_page":
      return {
        says: t("Posts words and a picture to a Page, sending the picture itself."),
        needs: t("A Meta app with posting permission (Meta reviews it), and a token for the Page."),
      };
    case "instagram":
      return {
        says: t(
          "Instagram only takes a picture from a public web address, and this computer has none. Until you give an address on your own website, posts for Instagram are on the list to post by hand.",
        ),
        needs: t(
          "A Meta app with Instagram posting permission (Meta reviews it), a professional account linked to a Page, and a place on your own website where pictures can be put.",
        ),
      };
    default:
      return {
        says: t("Not connected yet. Posts for it are on the list to post by hand."),
        needs: t("Its developer access, which you register. See the handover."),
      };
  }
}

/** The day and time of a post, in this computer's time and in the person's language. */
export const when = (ms: number) => full(ms);
export const hm = (ms: number) => clock(ms);
export const first = (text: string) => text.split("\n").find((l) => l.trim()) ?? "";
/** A time for a date and time field, in this computer's time. */
export const local = (ms: number) => {
  const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000);
  return d.toISOString().slice(0, 16);
};
/** The state to show: a post without an account needs no yes, so it is not "not said yes to". */
export const stateOf = (p: Pick<PostView, "state" | "connection_id">) =>
  !p.connection_id && ["draft", "needs_yes"].includes(p.state) ? "by_hand" : p.state;

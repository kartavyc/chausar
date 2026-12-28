import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { removalProblem, TeamRemovalImpact, type TeamRemovalReview } from "@/features/settings/team-removal";
import { prefs } from "@/kit/prefs";

vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time dateTime={new Date(at).toISOString()}>{at}</time>,
}));

const original = prefs.get();
afterEach(() => prefs.set(original));

const review: TeamRemovalReview = {
  revision: "synthetic-review",
  workspace_id: "workshop",
  workspace_name: "Workshop",
  personal_id: "workspace-lee",
  member_name: "Lee",
  devices: [
    { id: "desk", name: "Desk computer", role: "member", platform: "desktop", created_at: 1000 },
    { id: "pad", name: "Review tablet", role: "viewer", platform: null, created_at: 2000 },
  ],
  invites: [{ id: "invite", name: null, expires_at: 6000 }],
};

describe.each([
  [
    "en",
    "Confirmed devices losing access",
    "Unused invitations to cancel",
    "Unnamed invitation",
    "reconnect",
    "Team access changed",
    "same reviewed removal",
    "No unused invitations",
  ],
  [
    "hi",
    "पुष्टि किए गए डिवाइस जिनकी पहुँच हटेगी",
    "इस्तेमाल न किए गए निमंत्रण जो रद्द होंगे",
    "बिना नाम का निमंत्रण",
    "फिर जुड़ सकेंगे",
    "टीम की पहुँच बदल गई है",
    "वही कार्रवाई फिर से आज़मा सकते हैं",
    "कोई इस्तेमाल न किया गया निमंत्रण नहीं है",
  ],
] as const)(
  "team removal review in %s",
  (language, devices, invites, unnamed, reconnect, conflict, retry, empty) => {
    it("names the affected devices and invitations and describes scoped access", () => {
      prefs.set({ ...original, language });
      const markup = renderToStaticMarkup(<TeamRemovalImpact review={review} />);
      expect(markup).toContain(`aria-label="${devices}"`);
      expect(markup).toContain(`aria-label="${invites}"`);
      expect(markup).toContain("Desk computer");
      expect(markup).toContain("Review tablet");
      expect(markup).toContain(unnamed);
      expect(markup).toContain(reconnect);
      expect(markup).not.toContain(review.revision);
      expect(renderToStaticMarkup(<TeamRemovalImpact review={{ ...review, invites: [] }} />)).toContain(
        empty,
      );
    });

    it("gives different recovery instructions for changed access and an uncertain reply", () => {
      prefs.set({ ...original, language });
      expect(removalProblem("conflict")).toContain(conflict);
      expect(removalProblem("uncertain")).toContain(retry);
    });
  },
);

import { afterEach, describe, expect, it, vi } from "vitest";
import type { Me } from "@/contracts";
import { EngineError, type useCall } from "@/engine";
import { draftStore, park, restore } from "@/features/chat/drafts";
import {
  mentionFeedback,
  mentionProblem,
  reviewAgentMentions,
  reviewedMention,
} from "@/features/chat/mention-review";
import { prefs } from "@/kit/prefs";

const workspace = "ws_studio";
const asha = {
  id: "a_asha",
  name: "Asha",
  lead: false,
  hidden: false,
  state: "active",
  workspace_id: workspace,
} as const;
const renamed = { ...asha, name: "Asha Rao" };
const replacement = { ...asha, id: "a_replacement" };
const original = { id: asha.id, name: asha.name, label: asha.name };

describe("reviewing composer agent mentions", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    prefs.set({ ...prefs.get(), language: "en" });
  });

  it("distinguishes a rename from an agent with the same previous name", () => {
    expect(mentionProblem(original, renamed, workspace, true)).toBe("renamed");
    expect(mentionProblem(original, replacement, workspace, true)).toBe("unavailable");
    expect(mentionProblem(reviewedMention(renamed), renamed, workspace, true)).toBeUndefined();
    expect(mentionProblem(original, { ...asha, workspace_id: "ws_other" }, workspace, true)).toBe(
      "unavailable",
    );
    expect(mentionProblem(original, { ...asha, hidden: true }, workspace, true)).toBe("unavailable");
    expect(mentionProblem(original, { ...asha, state: "archived" }, workspace, true)).toBe("unavailable");
    expect(mentionProblem(original, asha, workspace, false)).toBe("access");
  });

  it("uses current access and never looks up a replacement by name", async () => {
    const me = {
      role: "member",
      may: ["messages.send"],
      agents: { [asha.id]: "view" },
    } satisfies Partial<Me>;
    const call = vi.fn(async (op: string) => (op === "people.me" ? me : asha));
    const check = () =>
      reviewAgentMentions(call as unknown as ReturnType<typeof useCall>, workspace, [original]);
    await expect(check()).rejects.toMatchObject({
      code: "conflict",
      message: "You can no longer message this agent. Remove the mention to continue.",
    });
    expect(call.mock.calls).toEqual([
      ["people.me", {}],
      ["agents.get", { id: asha.id }],
    ]);
  });

  it("stops if the exact agent disappeared without a roster event", async () => {
    const call = vi.fn(async (op: string) => {
      if (op === "people.me") return { role: "owner" };
      throw new EngineError({ code: "not_found", message: "That is not in this workspace." });
    });
    await expect(
      reviewAgentMentions(call as unknown as ReturnType<typeof useCall>, workspace, [original]),
    ).rejects.toMatchObject({ code: "conflict", message: mentionFeedback("unavailable", original.label) });
  });

  it("restores the same reviewed mention and uploaded file from saved draft storage", () => {
    const data = new Map<string, string>();
    vi.stubGlobal("window", new EventTarget());
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => data.get(key) ?? null,
      setItem: (key: string, value: string) => data.set(key, value),
      removeItem: (key: string) => data.delete(key),
    });
    const source = draftStore("mention-draft-first");
    const text = "मीरा की टिप्पणी पढ़ें";
    const mentions = [reviewedMention({ ...asha, name: "मीरा" })];
    const files = [
      {
        key: "attached",
        name: "proof.txt",
        size: 12,
        mime: "text/plain",
        file: { id: "file_proof", version: 1, sha256: "synthetic" },
      },
    ];
    source.set((draft) => ({ ...draft, text, mentions, files }));
    const saved = park(source);
    const persisted = data.get("chausar.chat-draft.v1.mention-draft-first");
    expect(persisted).toBeDefined();
    data.set("chausar.chat-draft.v1.mention-draft-second", persisted!);
    const reopened = draftStore("mention-draft-second");
    restore(reopened, saved);
    expect(reopened.get()).toMatchObject({ text, mentions, files, saved: [] });
  });

  it("keeps the same reviewed agent across a language change and localizes recovery", () => {
    const named = { ...asha, name: "You" };
    const mention = reviewedMention(named);
    prefs.set({ ...prefs.get(), language: "hi" });
    expect(reviewedMention(named).label).not.toBe(mention.label);
    expect(mentionProblem(mention, named, workspace, true)).toBeUndefined();
    expect(mentionFeedback("renamed", "मीरा")).toBe("इस एजेंट का नाम अब मीरा है। भेजने से पहले उल्लेख की जाँच करें।");
    expect(mentionFeedback("access", "मीरा")).toBe("अब आप इस एजेंट को संदेश नहीं भेज सकते। आगे बढ़ने के लिए उल्लेख हटाएँ।");
  });
});

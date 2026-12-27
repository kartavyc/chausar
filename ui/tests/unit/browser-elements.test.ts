import { describe, expect, it, vi } from "vitest";
import type { Agent, Profile, Tab } from "@/contracts";
import type { useCall } from "@/engine";
import { canReadTabs, elementLimit, readTab, reviewTabMention, tabRef } from "@/features/chat/tab-reference";

const element = { ref: "e24", stamp: "a".repeat(64) };
const tab = { id: "tab_1", workspace: "studio", profile: "profile_1", agent: "agent_1" };
const agent = { id: tab.agent, workspace_id: tab.workspace, state: "active" } as Agent;
const profile = { id: tab.profile, kind: "named", running: true, agents: [agent.id] } as Profile;
const live = {
  id: tab.id,
  profile_id: profile.id,
  live: true,
  state: "agent",
  url: "https://fixture.invalid/path",
} as Tab;

describe("Element notes in a tab mention", () => {
  it("persists identities only and never drops a malformed selection into a plain mention", () => {
    const fromPage = { ...element, label: "External words", url: live.url, html: "<p>Example</p>" };
    expect(readTab({ ...tab, elements: [fromPage] })).toEqual({ ...tab, elements: [element] });
    expect(readTab(tab)).toEqual(tab);
    expect(readTab({ ...tab, elements: [{ ...fromPage, share: true }] })).toEqual({
      ...tab,
      elements: [{ ...element, share: true }],
    });
    const longRefs = ["e36896691666", "e121007018249", "e18446744073709551615"].map((ref) => ({
      ...element,
      ref,
    }));
    expect(readTab({ ...tab, elements: longRefs })?.elements).toEqual(longRefs);
    for (const elements of [
      [],
      [element, element],
      [{ ...element, ref: "e1\nextra words" }],
      [{ ...element, ref: "e0" }],
      [{ ...element, ref: "e184467440737095516150" }],
      [{ ...element, stamp: "changed" }],
      Array.from({ length: elementLimit + 1 }, (_, i) => ({ ...element, ref: "e" + (i + 1) })),
    ])
      expect(readTab({ ...tab, elements })?.id).toBe("");
  });
  it("needs snapshot access, an active recipient and a live, accessible tab", () => {
    expect(canReadTabs({ ...agent, tools: ["browser.read"] }, tab.workspace)).toBe(true);
    expect(canReadTabs({ ...agent, tools: ["browser.read"] }, tab.workspace, true)).toBe(false);
    for (const tools of [[], ["browser.*"], ["browser.snapshot"]])
      expect(canReadTabs({ ...agent, tools }, tab.workspace, true)).toBe(true);
    expect(canReadTabs(agent, "elsewhere", true)).toBe(false);
    expect(canReadTabs({ ...agent, hidden: true }, tab.workspace, true)).toBe(false);
    expect(tabRef(agent, profile, live)).toEqual(tab);
    expect(tabRef(agent, { ...profile, agents: [] }, live)).toBeUndefined();
    expect(tabRef(agent, { ...profile, running: false }, live)).toBeUndefined();
    expect(tabRef(agent, profile, { ...live, live: false })).toBeUndefined();
    expect(
      tabRef(agent, profile, { ...live, dialog: { kind: "alert", message: "Confirm" } }),
    ).toBeUndefined();
    for (const state of ["person", "asked", "closed"] as const)
      expect(tabRef(agent, profile, { ...live, state })).toBeUndefined();
  });

  it("rechecks the reviewed excerpt and keeps page text out of the message instructions", async () => {
    const selected = { ...element, ref: "e103149922639" };
    const chosen = { ...tab, elements: [{ ...selected, share: true as const }] };
    const page = { ...selected, role: "button", excerpt: { text: "Read more", nearby: "A catalogue entry" } };
    const engine = vi.fn(async (op: string) => {
      switch (op) {
        case "agents.get":
          return agent;
        case "browser.profiles":
          return [profile];
        case "browser.tabs":
          return [live];
        case "people.me":
          return { role: "owner" };
        case "browser.elements":
          return { items: [page] };
      }
    });
    const call = engine as unknown as ReturnType<typeof useCall>;
    const signal = new AbortController().signal;
    const reviewed = await reviewTabMention(call, chosen, tab.workspace, agent.id, signal);
    expect(engine).toHaveBeenLastCalledWith(
      "browser.elements",
      { tab: tab.id, preview: [selected.ref] },
      signal,
    );
    expect(reviewed.scope).toContain(`Element 1 [${selected.ref}]`);
    expect(reviewed.scope).not.toContain(page.excerpt.text);
    expect(reviewed.excerpt).toBe("Element 1 · Button\nRead more\nA catalogue entry");
    page.stamp = "b".repeat(64);
    await expect(reviewTabMention(call, chosen, tab.workspace, agent.id, signal)).rejects.toMatchObject({
      code: "conflict",
    });
  });
});

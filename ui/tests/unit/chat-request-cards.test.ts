import { describe, expect, it } from "vitest";
import type { Part } from "@/contracts";
import { blocksOf } from "@/features/chat/parts";

const card = (kind: "approval" | "connection" | "task", id: string): Part => ({ type: "card", kind, id });
const one = (part: Part) => ({ kind: "one", part });

describe("permission requests in a single reply", () => {
  it("shows one decision once even across text, keeping the first position and separate approvals", () => {
    const request = card("approval", "apr_one");
    const other = card("approval", "apr_two");
    const note: Part = { type: "text", text: "I am waiting for your reply." };
    const task = card("task", "apr_one");
    const original = [request, note, other, { ...request }, task, task];
    expect(blocksOf(original)).toEqual([request, note, other, task, task].map(one));
    expect(original).toHaveLength(6);
    expect(blocksOf([request])).toEqual([one(request)]);
  });
  it("only collapses a connection for the same service and exact named account", () => {
    const first = card("connection", "gmail:con_one");
    const second = card("connection", "gmail:con_two");
    const different = card("connection", "gcal:con_one");
    const any = card("connection", "gmail");
    const approval = card("approval", "gmail:con_one");
    expect(blocksOf([first, second, any, different, { ...first }, any, approval])).toEqual(
      [first, second, any, different, any, approval].map(one),
    );
  });
});

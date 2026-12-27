import { describe, expect, it } from "vitest";
import { sample } from "@/features/specialists/sample";

const lines = (rows: unknown[], name = "history.jsonl") =>
  new File([rows.map((x) => JSON.stringify(x)).join("\n")], name);
const prompt = (text: string, ts = 1) => ({ text, ts, session_id: "fiction" });

describe("local specialist samples", () => {
  it("reads a bounded tail and keeps the last ten distinct requests at character boundaries", async () => {
    const long = "🌿".repeat(404);
    const result = await sample(
      lines([
        prompt("a".repeat(300000)),
        ...Array.from({ length: 15 }, (_, i) => prompt("Plan " + i, i)),
        prompt(" PLAN  14 "),
        prompt(long),
      ]),
    );
    expect(result).toEqual([
      "🌿".repeat(400),
      "PLAN 14",
      ...Array.from({ length: 8 }, (_, i) => "Plan " + (13 - i)),
    ]);
    expect(await sample(new File(["x".repeat(300000)], "session.json"))).toEqual([]);
    expect(
      await sample(new File(["bad line\n" + JSON.stringify(prompt("Read this"))], "history.jsonl")),
    ).toEqual(["Read this"]);
  });
  it("keeps user text only, without metadata, tool results, sidechains or credentials", async () => {
    const message = {
      type: "user",
      message: {
        role: "user",
        content: [
          { type: "tool_result", text: "Private tool" },
          { type: "text", text: "Reply to the shop" },
        ],
      },
    };
    const rows = [
      message,
      { ...message, isSidechain: true, message: { role: "user", content: "Hidden" } },
      { type: "assistant", content: "Assistant" },
      {
        type: "response_item",
        payload: { type: "message", role: "user", content: [{ type: "input_text", text: "Edit proposal" }] },
      },
      { type: "event_msg", payload: { type: "user_message", message: "Edit proposal" } },
      { type: "event_msg", payload: { type: "agent_message", message: "Never" } },
      { project: "/somewhere", timestamp: 7, display: "Plan the week" },
      prompt("password: example"),
      prompt("<environment_context>private"),
      prompt("# AGENTS.md instructions"),
      { text: "not an index" },
      {
        type: "USER_INPUT",
        source: "USER_EXPLICIT",
        content: "private<USER_REQUEST>Check the brief</USER_REQUEST>",
      },
    ];
    expect(await sample(lines(rows))).toEqual([
      "Check the brief",
      "Plan the week",
      "Edit proposal",
      "Reply to the shop",
    ]);
    expect(await sample(lines([prompt("unexpected")], "unrelated.jsonl"))).toEqual([]);
    expect(
      await sample(
        new File(
          [
            JSON.stringify({
              messages: [
                { type: "user", content: [{ text: "अगला काम" }] },
                { type: "gemini", content: "private" },
              ],
            }),
          ],
          "chat.json",
        ),
      ),
    ).toEqual(["अगला काम"]);
  });
});

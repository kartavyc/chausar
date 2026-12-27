import { expect, it } from "vitest";
import type { PaletteTool } from "@/contracts";
import { mailOutput, mailSteps } from "@/features/workflows/mail-output";

function tools(...names: ("inbox.send" | "inbox.draft")[]) {
  return {
    tools: new Map<string, PaletteTool>(
      names.map((name) => [
        name,
        {
          name,
          area: "inbox",
          title: name,
          about: "",
          effect: name === "inbox.send" ? "send" : "write",
          connector: false,
        },
      ]),
    ),
  };
}

it("binds the reply and the reply draft to the same triggering arrival", () => {
  const choices = mailSteps(tools("inbox.send", "inbox.draft"), "reply");
  expect(choices.map(({ id }) => id)).toEqual(["reply", "reply-draft"]);
  for (const { id, step } of choices) {
    expect(step.config.tool).toBe(id === "reply" ? "inbox.send" : "inbox.draft");
    expect(step.config.input).toEqual({
      reply_to_message_id: "{{ trigger.message_id }}",
      thread_id: "{{ trigger.thread_id }}",
      route: "{{ trigger.event.reply_route }}",
      to: "{{ trigger.from }}",
    });
  }
});

it("requires an explicit account for new email and uses only the available Inbox tools", () => {
  const choices = mailSteps(tools("inbox.draft"), "new email");
  expect(choices.map(({ id }) => id)).toEqual(["draft"]);
  expect(choices[0]?.step.config.input).toEqual({
    channel: "",
    from: { connection_id: "", account_id: "" },
  });
  expect(mailOutput("inbox.send", { thread_id: "thread", from: { account_id: "account" } })).toBeUndefined();
  expect(mailOutput("inbox.draft", { from: { account_id: "" } })).toBe("new");
});

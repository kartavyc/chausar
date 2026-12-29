import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Conversation, QueuedMessage } from "@/contracts";
import { AddToReply, type Reply, steeringReason, waitingReason } from "@/features/chat/queue-reply";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

function render(reason: string, replies: Reply[] = []) {
  const message: QueuedMessage = {
    id: "one",
    conversation_id: "room",
    text: "Check the paint",
    sender: { kind: "owner" },
    created_at: 1,
    files: [],
    skills: [],
    reason,
    state: "waiting",
  };
  // The queue row now owns its explanation even when there is no action.
  const chat = { state: "open", active: replies.map((r) => r.run) } as Conversation;
  return renderToStaticMarkup(
    <>
      <span>{waitingReason(chat, [message], 0, true)}</span>
      <AddToReply
        message={message}
        replies={replies}
        join={() => {}}
        joining={false}
        pending={false}
        indent={false}
      />
    </>,
  );
}

it("shows why a routine kept the message in line even without an eligible chat reply", () => {
  const reason = "A routine is running. Leave this message in line until it finishes.";
  expect(render(reason)).toContain(reason);
  prefs.set({ ...original, language: "hi" });
  const shown = render(reason);
  expect(shown).toContain("एक रूटीन चल रहा है");
  expect(shown).not.toContain("button");
  expect(
    steeringReason("Another agent requested this work. Leave this message in line for a separate reply."),
  ).toContain("दूसरे एजेंट");
  expect(steeringReason("You do not have permission to add this message. It is still in line.")).toContain(
    "अनुमति",
  );
});

it("distinguishes a provider limitation from temporary failure without echoing unrecognized details", () => {
  const replies: Reply[] = [
    { run: { id: "reply", agent_id: "a", state: "working", turn: 1, waiting_for: [] } },
  ];
  prefs.set({ ...original, language: "hi" });
  const unsupported = "This AI cannot take new messages while answering. Leave this message in line.";
  expect(render(unsupported, replies)).toContain("यह AI जवाब देते समय");
  expect(
    render(
      "This reply cannot take changes right now. Leave the message in line or try again later.",
      replies,
    ),
  ).toContain("बाद में फिर कोशिश करें");
  expect(render(unsupported + " Private detail", replies)).not.toContain("Private detail");
  const unknown = render("Private detail");
  expect(unknown).not.toContain("Private detail");
  expect(unknown).toContain("अलग जवाब के लिए कतार में है।");
  expect(unknown).not.toContain("button");
});

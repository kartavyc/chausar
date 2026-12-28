import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Approval, Shown } from "@/contracts";
import { answerOf } from "@/features/approvals/answer";
import { yesLabel } from "@/features/approvals/card";
import { EmailReview, emailKind } from "@/features/approvals/email";
import { mcpBatch } from "@/features/approvals/mcp-batch";
import { prefs } from "@/kit/prefs";

const initial = prefs.get();
afterEach(() => prefs.set(initial));

const envelope = [
  { label: "Server", text: "Studio" },
  { label: "MCP action", text: "COMPOSIO_MULTI_EXECUTE_TOOL", digest: "installation" },
  { label: "Session id", text: "[redacted]", written: true },
];
const mail = [
  { label: "Batch action", text: "GMAIL_SEND_EMAIL" },
  { label: "To", text: "first@example.test" },
  { label: "Cc", text: "copy@example.test" },
  { label: "Bcc", text: "blind@example.test" },
  { label: "Message", text: "First message" },
  { label: "Thread id", text: "thread-one", written: true },
];
const chat = [
  { label: "Batch action", text: "SLACK_SEND_MESSAGE" },
  { label: "Chat channel", text: "C123" },
  { label: "Message", text: "<script>", display: "[marked] <script>", warning: "Warning" },
  { label: "Thread ts", text: "thread-two", written: true },
];
const post = [
  { label: "Batch action", text: "TWITTER_CREATION_OF_A_POST" },
  { label: "Message", text: "Public" },
];
function request(shown: Shown[]) {
  return {
    id: "ask",
    tool: "mcp.studio.composio_multi_execute_tool",
    effect: "admin",
    input: { session_id: "synthetic-session" },
    facts: { effect: "admin", connector: "mcp", bound: "bound-all", object_id: "access", shown },
  } as Approval;
}

it("shows each action with its own recipients, arguments and warnings under a single decision", () => {
  const a = request([
    ...envelope,
    ...mail,
    ...chat,
    ...post,
    ...mail,
    { label: "Local MCP program", text: "local" },
  ]);
  expect(emailKind(a)).toBeUndefined();
  expect(mcpBatch(a)?.actions.map(({ lines }) => lines)).toEqual([mail, chat, post, mail]);
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...initial, language });
    const html = renderToStaticMarkup(<EmailReview approval={a} all />);
    expect(html).toContain(language === "hi" ? "सभी 4 कार्रवाइयों" : "all 4 actions");
    expect(html).toContain(language === "hi" ? "Slack पर संदेश भेजें" : "Send a Slack message");
    expect(html).toContain(language === "hi" ? "X पर पोस्ट प्रकाशित करें" : "Publish a post on X");
    expect(html).toContain(language === "hi" ? "गुप्त प्रतिलिपि (Bcc)" : "Bcc");
    expect(html.match(/blind@example\.test/g)).toHaveLength(2);
    expect(html.indexOf("thread-one")).toBeLessThan(html.indexOf("C123"));
    expect(html.indexOf("thread-two")).toBeLessThan(html.indexOf("Public"));
    expect(html).toContain("[marked] &lt;script&gt;");
    expect(html).toContain("local");
    expect(html).not.toMatch(/<script>|<button|synthetic-session|href=/);
    expect(yesLabel(a)).toBe(language === "hi" ? "सभी 4 को एक बार मंज़ूर करें" : "Approve all 4 once");
  }
  const input = { tools: [mail, chat, post, mail] };
  const answer = answerOf(a, input, input, { approve: true }, a.facts.bound);
  expect(answer).toMatchObject({ id: "ask", approve: true, remember: "no", seen: "bound-all" });
  expect(answer.input).toBeUndefined();
});

it("retains the single Gmail review and rejects unbound or caller-written action headings", () => {
  const a = request([...envelope, ...mail]);
  expect(emailKind(a)).toBe("connected");
  expect(yesLabel(a)).toBe("Send it");
  expect(renderToStaticMarkup(<EmailReview approval={a} />)).toContain("No subject");
  expect(yesLabel(request([...envelope, ...post]))).toBe("Publish it");
  for (const changed of [
    { ...a, facts: { ...a.facts, bound: null } },
    { ...a, facts: { ...a.facts, connector: "other" } },
    request([...envelope.map((row) => ({ ...row, written: true })), ...mail]),
    request([...envelope, ...mail.map((row) => ({ ...row, written: true }))]),
    request([...envelope, ...Array(13).fill(mail).flat()]),
  ])
    expect(mcpBatch(changed)).toBeUndefined();
});

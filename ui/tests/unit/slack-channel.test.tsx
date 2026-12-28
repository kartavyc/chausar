import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { ThreadView } from "@/contracts";
import { SlackChannelForm, SlackChannelSettings } from "@/features/inbox/slack-channel";
import { prefs } from "@/kit/prefs";

const mutate = vi.hoisted(() => vi.fn());
vi.mock("@/engine", () => ({
  useAction: () => ({ mutate, isPending: false }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ team: [{ id: "agent", name: "Workshop", state: "active" }] }),
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  vi.clearAllMocks();
});

const channel: NonNullable<ThreadView["slack_channel"]> = {
  revision: "c1",
  channel_id: "C1",
  configured: true,
  default_listen: "mentions",
  default_agent_id: "agent",
  policy: { agent_id: null, listen: "inherit", guidance: "</textarea><script>test</script>" },
};
const show = (settings: ThreadView["slack_channel"], group = true, service = "slack") =>
  renderToStaticMarkup(
    <SlackChannelSettings
      view={
        {
          thread: { id: "t1", channel: service, group_chat: group, assigned_agent: "agent" },
          slack_channel: settings,
        } as ThreadView
      }
    />,
  );

it("shows only the effective mode in an eligible Slack channel, without saving or exposing guidance", () => {
  expect(show(undefined)).toBe("");
  expect(show(channel, false)).toBe("");
  expect(show(channel, true, "telegram")).toBe("");
  expect(show(channel)).toContain("Mentions only");
  expect(show(channel)).not.toContain("script");
  const all = { ...channel, policy: { ...channel.policy, listen: "all" as const } };
  expect(show(all)).toContain("Every message");
  expect(show({ ...all, default_listen: "off" })).toContain("Off");
  expect(show({ ...all, default_agent_id: null })).toContain("Off");
  expect(show({ ...channel, default_agent_id: "other" })).toContain("Assign this thread to the channel bot");
  expect(mutate).not.toHaveBeenCalled();
});

it("labels the bot choices, guidance and review boundary in both languages", () => {
  for (const [language, title, bot, guidance, warning] of [
    [
      "en",
      "Slack channel settings",
      "Default bot for this Slack account",
      "Channel guidance",
      "Nothing is sent automatically.",
    ],
    ["hi", "Slack चैनल की सेटिंग", "इस Slack खाते का डिफ़ॉल्ट बॉट", "चैनल के लिए सुझाव", "अपने आप कुछ नहीं भेजा जाएगा।"],
  ] as const) {
    prefs.set({ ...original, language });
    expect(show(channel)).toContain(title);
    const html = renderToStaticMarkup(
      <SlackChannelForm threadId="t1" channel={channel} revision="rev" close={() => {}} />,
    );
    expect(html).toContain(bot);
    expect(html).toContain(guidance);
    expect(html).toContain(warning);
    expect(html).toContain('maxLength="4000"');
    expect(html).toContain("&lt;/textarea&gt;&lt;script&gt;");
    expect(html).not.toContain("<script>");
    expect(html).not.toContain('role="alert"');
  }
  expect(mutate).not.toHaveBeenCalled();
});

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ContextUse } from "@/contracts";
import { ContextReading } from "@/features/chat/usage";

const row: ContextUse = {
  agent_id: "agent",
  provider_id: "fixture",
  used_tokens: 790,
  window_tokens: null,
  percent: null,
  reported: false,
  compact_next: false,
  session: false,
  input_tokens: null,
  cached_tokens: null,
  output_tokens: null,
};

describe("chat context readings", () => {
  it("keeps an estimated message count distinct from a known model limit", () => {
    const view = renderToStaticMarkup(<ContextReading row={{ ...row, window_tokens: 1000 }} />);
    expect(view).toContain("About 790 tokens of recent messages.");
    expect(view).toContain("The model limit is 1,000 tokens.");
    expect(view).not.toContain("790 of 1,000");
  });

  it("shows measured use with an unknown limit and separately shows last-reply accounts", () => {
    const view = renderToStaticMarkup(
      <ContextReading row={{ ...row, reported: true, input_tokens: 200, cached_tokens: 150 }} />,
    );
    expect(view).toContain("790 tokens in context. Limit unknown.");
    expect(view).toContain("Last reply");
    expect(view).toContain("150 of those reused from cache");
  });
});

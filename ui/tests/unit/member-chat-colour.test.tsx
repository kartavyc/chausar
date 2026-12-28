import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, test, vi } from "vitest";
import type { Sender } from "@/engine";
import { ReplyTint } from "@/features/agents/reply-tint";
import { MemberChatColours, useMemberChatTint } from "@/features/chat/member-colours";

const fixture = vi.hoisted(() => ({
  online: true,
  available: true,
  colours: { owner: "#123456", members: { "device-a": "#ab2345" }, own: null },
}));

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHas: () => fixture.available,
  useOp: () => ({ data: fixture.colours }),
  useSignal: () => {},
  useWorkspace: () => ({ id: "workspace-a" }),
}));

vi.mock("@/shell/role", () => ({ useMay: () => fixture.online }));

beforeEach(() => {
  fixture.online = true;
  fixture.available = true;
});

function Line({ sender, workspace }: { sender: Sender; workspace: string }) {
  const color = useMemberChatTint(sender, workspace);
  return (
    <ReplyTint color={color} fallback="default-bubble">
      Workshop notes
    </ReplyTint>
  );
}

function line(sender: Sender, workspace = "workspace-a") {
  return renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <MemberChatColours>
        <Line sender={sender} workspace={workspace} />
      </MemberChatColours>
    </QueryClientProvider>,
  );
}

test("applies chat colours only to the matching human sender in the current workspace", () => {
  const member: Sender = { kind: "person", device_id: "device-a" };
  expect(line(member)).toContain("#ab2345");
  expect(line({ kind: "owner" })).toContain("#123456");
  expect(line({ kind: "agent", agent_id: "device-a" })).toContain("default-bubble");
  expect(line({ kind: "person", device_id: "__proto__" })).not.toContain("color-mix");
  expect(line(member, "workspace-b")).not.toContain("color-mix");
  fixture.online = false;
  expect(line(member)).not.toContain("color-mix");
  fixture.available = false;
  fixture.online = true;
  expect(line(member)).not.toContain("color-mix");
});

test("the shared bubble keeps its default surface when given a non-colour value", () => {
  const html = renderToStaticMarkup(
    <ReplyTint color="var(--accent)" className="message" fallback="default-bubble">
      Workshop notes
    </ReplyTint>,
  );
  expect(html).toBe('<div class="message default-bubble">Workshop notes</div>');
});

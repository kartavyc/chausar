import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Agent } from "@/engine";
import { Management } from "@/features/agents/management";
import { prefs } from "@/kit/prefs";

const { choices, person, status } = vi.hoisted(() => ({
  choices: vi.fn(),
  person: vi.fn(),
  status: vi.fn(),
}));
vi.mock("@/engine", () => ({ useOp: person, useStatus: status }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Choices: (props: { options: { label: string }[] }) => {
    choices(props);
    return props.options.map((option) => option.label).join(" ");
  },
}));

const save = vi.fn();
const manager = { id: "manager", name: "Mira", state: "active" } as Agent;
const agent = { ...manager, management: { mode: "chat" as const, revision: "seen" } };
const show = () => renderToStaticMarkup(<Management agent={agent} save={save} />);
const host = { role: "owner", host_owner: true };

afterEach(() => {
  vi.clearAllMocks();
  prefs.set({ ...prefs.get(), language: "en" });
});

it("binds the displayed revision and requests confirmation only for wider access", () => {
  status.mockReturnValue({ state: "online" });
  person.mockReturnValue({ data: host });
  const html = show();
  expect(html).toContain("Manage other agents");
  expect(html).toContain("Webhooks and background helpers");
  const { value, onChange } = choices.mock.calls[0]![0];
  expect(value).toBe("chat");
  onChange("chat");
  expect(save).not.toHaveBeenCalled();
  onChange("off");
  expect(save).toHaveBeenCalledWith({ id: "manager", management: { mode: "off", revision: "seen" } }, []);
  onChange("chat_and_check_ins");
  expect(save).toHaveBeenLastCalledWith(
    { id: "manager", management: { mode: "chat_and_check_ins", revision: "seen" } },
    ["Manage other agents", expect.stringContaining("recurring check-ins")],
  );
});

it("does not offer edits to remote, paired, offline or unverified clients or older engines", () => {
  status.mockReturnValue({ state: "online" });
  for (const data of [{ role: "member" }, { ...host, host_owner: false }, { ...host, device_id: "paired" }]) {
    person.mockReturnValue({ data });
    show();
  }
  person.mockReturnValue({ data: host, error: new Error("Disconnected") });
  show();
  person.mockReturnValue({ data: host });
  expect(renderToStaticMarkup(<Management agent={manager} save={save} />)).toBe("");
  renderToStaticMarkup(<Management agent={{ ...agent, state: "archived" }} save={save} />);
  status.mockReturnValue({ state: "connecting" });
  show();
  expect(choices).not.toHaveBeenCalled();
});

it("explains the choices and approval limits in Hindi", () => {
  status.mockReturnValue({ state: "online" });
  person.mockReturnValue({ data: host });
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(show()).toContain("दूसरे एजेंट सँभालें");
  expect(show()).toContain("मंज़ूरी");
  expect(show()).toContain("नियमित जाँच");
});

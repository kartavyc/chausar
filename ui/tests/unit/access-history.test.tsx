import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HistoryEntries, historyKinds } from "@/features/settings/access-history";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";

vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));

const original = prefs.get();
afterEach(() => prefs.set(original));

type Entry = ComponentProps<typeof HistoryEntries>["changes"][number];
type Details = NonNullable<Entry["granted"]>["agent_changes"];
function render(details?: Details, term = "", filter = "all", priorRole: "member" | "viewer" = "member") {
  const grant = { role: "member" as const, rooms: ["Workshop"] };
  const changes: Entry[] = [
    {
      seq: 2,
      at: 200,
      kind: "agents",
      device: "Phone",
      changed_by: "Shop desk",
      prior: { ...grant, role: priorRole },
      granted: { ...grant, agent_changes: details },
    },
    { seq: 1, at: 100, kind: "role", device: "Tablet", prior: { ...grant, role: "viewer" }, granted: grant },
  ];
  const kinds = new Map([
    ["agents", t("Agent access changed")],
    ["role", t("Role changed")],
  ]);
  return renderToStaticMarkup(<HistoryEntries changes={changes} kinds={kinds} filter={filter} term={term} />);
}

describe.each([
  [
    "en",
    "Read and chat (previously Manage agent)",
    "No access (previously Read chats)",
    "Agents added later would be hidden.",
    "Access to future agents was restored.",
    "weren’t recorded",
    "stayed the same",
    "set limits",
    "extra limits",
  ],
  [
    "hi",
    "पढ़ें और चैट करें (पहले एजेंट संभालें)",
    "कोई ऐक्सेस नहीं (पहले चैट पढ़ें)",
    "बाद में जोड़े जाने वाले एजेंट छिपे रहेंगे।",
    "बाद में जुड़ने वाले एजेंटों की पहुँच फिर से दी गई।",
    "दर्ज नहीं हुई थी",
    "कोई बदलाव नहीं हुआ",
    "सीमाएँ लगाईं",
    "अतिरिक्त सीमाएँ",
  ],
] as const)("owner history in %s", (language, chat, none, hidden, included, missing, same, set, removed) => {
  it("searches the recorded names and localized levels and shows the affected workspace once", () => {
    prefs.set({ ...original, language });
    const change: Details = {
      levels: [
        { name: "Orders · 111111", before: "manage", after: "chat" },
        { name: "Orders · 222222", before: "view", after: "none" },
      ],
      new_agents_included: false,
    };
    for (const term of ["orders", chat.toLocaleLowerCase(), none.toLocaleLowerCase(), "shop desk"]) {
      const html = render(change, term);
      expect(html).toContain("Orders · 111111 · " + chat);
      expect(html).toContain("Orders · 222222 · " + none);
      expect(html).toContain("Phone");
      expect(html).toContain("Shop desk");
      expect(html).toContain(hidden);
      expect(html).not.toContain("Tablet");
      expect(html.match(/Workshop/g)).toHaveLength(1);
      expect(html).not.toContain("→");
    }
    expect(render(change, "orders", "role")).toContain('role="status"');
    expect(render(change, "", "role")).toContain("→");
  });

  it("shows the role change that restored a saved agent level with the workspace only once", () => {
    prefs.set({ ...original, language });
    const change: Details = { levels: [{ name: "Orders", before: "view", after: "chat" }] };
    const html = render(change, t("Viewer").toLocaleLowerCase(), "agents", "viewer");
    expect(html).toContain([t("Viewer"), t("Member")].join(" → ") + " · Workshop");
    expect(html.match(/Workshop/g)).toHaveLength(1);
    expect(html).toContain("Orders");
    expect(html).not.toContain(missing);
    expect(html).not.toContain(hidden);
  });

  it("distinguishes an unchanged current grant from a missing historical snapshot", () => {
    prefs.set({ ...original, language });
    const legacy = render(undefined, "", "agents");
    expect(legacy).toContain(missing);
    expect(legacy).not.toContain(same);
    expect(legacy).not.toContain("→");
    expect(legacy).not.toContain("Workshop");
    expect(render(undefined, "workshop", "agents")).toContain('role="status"');
    for (const device_limit of ["set", "removed"] as const) {
      const html = render({ levels: [], device_limit });
      expect(html).toContain(t("Device limits changed"));
      expect(html).not.toContain(t("Agent access changed"));
      expect(html).toContain(device_limit === "set" ? set : removed);
      expect(html).toContain(same);
      expect(html).not.toContain(missing);
      expect(html).not.toContain(hidden);
    }
    expect(render({ levels: [], new_agents_included: true })).toContain(included);
  });
});

describe.each(["en", "hi"] as const)("access snapshots in %s", (language) => {
  it("matches a device by its whole reference and searches both sides of the role edit", () => {
    prefs.set({ ...original, language });
    const base = { role: "member" as const, rooms: ["Desk"] };
    const entry: Entry = {
      seq: 6,
      at: 150,
      kind: "agents",
      device: "Tablet",
      changed_by: "Reception",
      identity: {
        member: "Nila",
        device_ref: "123456-first",
        actor_member: "Lee",
        actor_ref: "987654-second",
      },
      prior: { ...base, custom_roles: ["Earlier shift"] },
      granted: { ...base, custom_roles: ["New shift"], agent_changes: { levels: [] } },
    };
    const other = { ...entry, seq: 5, identity: { device_ref: "123456-other" }, device: "Other device" };
    for (const term of ["earlier shift", "new shift", "nila", "lee", "987654", ""]) {
      const html = renderToStaticMarkup(
        <HistoryEntries
          changes={[entry, other]}
          kinds={historyKinds()}
          filter="custom_roles"
          term={term}
          deviceRef="123456-first"
        />,
      );
      expect(html).toContain(t("Custom roles changed"));
      expect(html).toContain("Nila · Tablet · 123456");
      expect(html).toContain("Lee · Reception · 987654");
      expect(html).not.toContain("Other device");
      expect(html).not.toContain("123456-first");
      expect(html).not.toContain(t("Device limits changed"));
    }
  });

  it("shows one ordinary role change under either filter with its effective levels", () => {
    prefs.set({ ...original, language });
    const entry: Entry = {
      seq: 4,
      at: 150,
      kind: "role",
      device: "Counter",
      prior: { role: "viewer", rooms: null },
      granted: {
        role: "member",
        rooms: null,
        workspace_levels: [
          { workspace: "Studio", levels: [{ name: "Orders", before: "view", after: "manage" }] },
        ],
      },
    };
    for (const filter of ["role", "agents"]) {
      const html = renderToStaticMarkup(
        <HistoryEntries changes={[entry]} kinds={historyKinds()} filter={filter} term="orders" />,
      );
      expect(html).toContain(t("Role changed"));
      expect(html).toContain("Studio · Orders · " + t("Manage agent"));
      expect(html).toContain(t("Read chats"));
      expect(html).not.toContain(t("Access to existing agents stayed the same."));
    }
  });
});

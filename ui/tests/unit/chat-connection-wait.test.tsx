import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Connection } from "@/contracts";
import { RequiredConnection } from "@/features/connections/required";
import { prefs } from "@/kit/prefs";

const { list } = vi.hoisted(() => ({ list: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useOp: () => ({ data: list() }),
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useOwner: () => true,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  list.mockReset();
});

const alternate = { id: "con_alternate", state: "ready", account: { name: "Alternate mailbox" } };
const requested = { id: "con_work", account: { name: "Requested mailbox" } };

function card(state?: Connection["state"]) {
  list.mockReturnValue({
    connectors: [
      {
        id: "gmail",
        name: "Gmail",
        enables: "Read mail",
        sign_in: ["oauth"],
        connections: state ? [alternate, { ...requested, state }] : [alternate],
      },
    ],
  });
  return renderToStaticMarkup(<RequiredConnection target="gmail:con_work" />);
}

it.each([
  [
    "en",
    "This account is unavailable. Review the task before changing accounts.",
    "Reconnect the same account to continue.",
    "Direct account connected",
  ],
  [
    "hi",
    "यह खाता उपलब्ध नहीं है। खाता बदलने से पहले काम की जाँच करें।",
    "आगे बढ़ने के लिए वही खाता फिर जोड़ें।",
    "खाता सीधे जुड़ा है",
  ],
] as const)("reports readiness for the requested account in %s", (language, missing, repair, ready) => {
  prefs.set({ ...original, language });
  const onlyAlternate = card();
  expect(onlyAlternate).toContain(missing);
  expect(onlyAlternate).not.toContain(ready);
  expect(onlyAlternate).not.toContain("<button");
  expect(card("expired")).toContain(repair);
  expect(card("ready")).toContain(ready);
});

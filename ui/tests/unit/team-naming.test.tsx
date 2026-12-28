import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { TeamNaming } from "@/features/settings/team-naming";
import { prefs } from "@/kit/prefs";

const call = vi.hoisted(() => vi.fn());
const has = vi.hoisted(() => vi.fn(() => true));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => call,
  useHas: has,
}));
vi.mock("@/kit/time", () => ({
  useNow: () => 1000,
  full: () => "29 Dec",
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  call.mockClear();
  has.mockReset();
});

const offer = {
  id: "offer",
  workspace_name: "Shared Studio",
  email: "rhea@example.test",
  device_name: "Tablet",
  expires_at: 3000,
};

function page(data: Partial<NonNullable<Parameters<typeof TeamNaming>[0]["status"]["data"]>>) {
  const status = {
    data: {
      can_manage: false,
      can_offer: false,
      can_rename: false,
      devices: [],
      grant: null,
      offer: null,
      check_url: null,
      ...data,
    },
  } as Parameters<typeof TeamNaming>[0]["status"];
  return renderToStaticMarkup(<TeamNaming status={status} />);
}

for (const [language, words] of [
  [
    "en",
    {
      heading: "Shared workspace naming",
      review: "Review naming offer",
      cancel: "Cancel naming offer",
      decline: "Decline naming offer",
      person: "Verify rhea@example.test to accept on this device.",
      reclaim: "Take back naming control",
    },
  ],
  [
    "hi",
    {
      heading: "साझा कार्यक्षेत्र का नाम",
      review: "नाम बदलने के प्रस्ताव की समीक्षा करें",
      cancel: "नाम बदलने का प्रस्ताव रद्द करें",
      decline: "नाम बदलने का प्रस्ताव ठुकराएँ",
      person: "इस डिवाइस पर स्वीकार करने के लिए rhea@example.test सत्यापित करें।",
      reclaim: "नाम बदलने का अधिकार वापस लें",
    },
  ],
] as const) {
  it(`reviews the offer locally and shows recovery in ${language}`, () => {
    prefs.set({ ...original, language });
    const owner = page({
      can_manage: true,
      can_offer: true,
      devices: [{ device_id: "tablet", device_name: "Tablet" }],
    });
    expect(owner).toContain(words.heading);
    expect(owner).toContain(words.review);
    const pending = page({ can_manage: true, offer });
    expect(pending).toContain(words.cancel);
    expect(pending).not.toContain(words.decline);
    expect(page({ can_manage: true, grant: { ...offer, expires_at: null } })).toContain(words.reclaim);
    expect(call).not.toHaveBeenCalled();
  });

  it(`shows a verification prompt only for an active offer in ${language}`, () => {
    prefs.set({ ...original, language });
    const check_url = "https://check.example.test/person";
    const recipient = page({ offer, check_url });
    expect(recipient).toContain(words.person);
    expect(recipient).toContain("Shared Studio");
    expect(recipient).toContain(words.decline);
    expect(recipient).not.toContain(words.cancel);
    expect(recipient).not.toContain(words.reclaim);
    expect(page({ offer: { ...offer, expires_at: 1000 }, check_url })).toBe("");
    expect(page({})).toBe("");
    expect(call).not.toHaveBeenCalled();
  });

  it(`shows decline without email verification only when the server offers it in ${language}`, () => {
    prefs.set({ ...original, language });
    expect(page({ offer })).toContain(words.decline);
    expect(page({ offer })).not.toContain(words.person);
    expect(page({ grant: { ...offer, expires_at: null } })).not.toContain(words.decline);
    has.mockReturnValue(false);
    expect(page({ offer, check_url: "https://check.example.test/person" })).not.toContain(words.decline);
    expect(call).not.toHaveBeenCalled();
  });
}

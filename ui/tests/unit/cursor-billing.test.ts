import { expect, it, vi } from "vitest";
import { said } from "@/i18n/said";

const prefs = vi.hoisted(() => ({ language: "en" }));
vi.mock("@/kit/prefs", () => ({ prefs: { get: () => prefs } }));

it("shows distinct guidance for Cursor payment setup and plan depletion in English and Hindi", () => {
  const english = [
    "Your Cursor account needs a payment method.",
    "Add a payment method in your Cursor account, then try again.",
    "You have used up your Cursor plan.",
    "Upgrade your Cursor plan or choose another provider.",
  ];
  expect(english.map((line) => said(line))).toEqual(english);

  prefs.language = "hi";
  expect(english.map((line) => said(line))).toEqual([
    "आपके Cursor खाते में भुगतान का तरीका जोड़ना होगा।",
    "अपने Cursor खाते में भुगतान का तरीका जोड़ें, फिर कोशिश करें।",
    "आपने अपने Cursor प्लान की पूरी सीमा इस्तेमाल कर ली है।",
    "अपना Cursor प्लान अपग्रेड करें या कोई दूसरी AI सेवा चुनें।",
  ]);
});

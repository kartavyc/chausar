import { afterEach, expect, it } from "vitest";
import type { Output } from "@/engine";
import { prefs } from "@/kit/prefs";
import { controlPermissionIssue, screenPermissionIssue } from "@/features/computer/permissions";

type Permissions = Output<"computer.status">["permissions"];

const original = prefs.get();
afterEach(() => prefs.set(original));

it("keeps missing Accessibility and optional screen recording distinct", () => {
  const permissions: Permissions = {
    platform: "macos",
    verified: false,
    control: false,
    screen: false,
    guidance: [
      {
        permission: "accessibility",
        steps:
          "On the Mac running Chausar, open System Settings, then Privacy & Security, then Accessibility, and turn on Chausar.",
      },
      {
        permission: "screen_recording",
        steps:
          "On the Mac running Chausar, open System Settings and allow Screen & System Audio Recording under Privacy & Security, then reopen Chausar.",
      },
    ],
  };
  expect(controlPermissionIssue(permissions)).toContain("Accessibility");
  expect(controlPermissionIssue({ ...permissions, control: true })).toBeNull();
  expect(screenPermissionIssue(permissions)).toContain("Screen & System Audio Recording");
  prefs.set({ ...original, language: "hi" });
  expect(controlPermissionIssue(permissions)).toContain("ऐक्सेसिबिलिटी");
  expect(screenPermissionIssue(permissions)).toContain("Chausar दोबारा खोलें");
});

it("explains server and locked desktop problems without prompting for Mac permission", () => {
  const permissions: Permissions = {
    platform: "linux",
    verified: false,
    control: false,
    screen: false,
    guidance: [
      {
        permission: "session",
        steps:
          "The machine running Chausar has no X11 display. To control apps, run Chausar on a computer with a supported desktop session.",
      },
    ],
  };
  expect(controlPermissionIssue(permissions)).toContain(
    "run Chausar on a computer with a supported desktop session",
  );
  prefs.set({ ...original, language: "hi" });
  expect(controlPermissionIssue(permissions)).toContain("X11 डिस्प्ले नहीं है");
  expect(
    controlPermissionIssue({
      ...permissions,
      platform: "windows",
      guidance: [
        {
          permission: "session",
          steps:
            "The Windows display on the computer running Chausar is locked. Ask the person at that computer to unlock it.",
        },
      ],
    }),
  ).toContain("Windows डिस्प्ले लॉक");
});

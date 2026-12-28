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
          "On the Mac running Chausar, open System Settings, then Privacy & Security, then Accessibility, and turn on Chausar. On macOS 27, look for System & App Protection Override. If Chausar is already on, turn it off and on again after an update.",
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
  expect(controlPermissionIssue(permissions)).toContain("System & App Protection Override खोजें");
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
          "The computer running Chausar has no X11 display. If it is a server without a desktop, connect to Chausar on a computer that has the app you need. If it has a desktop, choose an X11 session when signing in there.",
      },
    ],
  };
  expect(controlPermissionIssue(permissions)).toContain("server without a desktop");
  prefs.set({ ...original, language: "hi" });
  expect(controlPermissionIssue(permissions)).toContain("X11 डिस्प्ले नहीं है");
  expect(controlPermissionIssue(permissions)).toContain("जिस पर ज़रूरी ऐप है");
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

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import {
  folderLimit,
  mayReviewFolders,
  pathProblem,
  readFolders,
  reviewFolders,
  visiblePath,
  writeFolders,
} from "@/features/channel-folders/folders";
import { folderPicker, isDesktopHost } from "@/features/channel-folders/picker";
import { FolderReview } from "@/features/channel-folders/review";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  vi.unstubAllGlobals();
});

it("requires all three supported operations and an unpaired host owner", () => {
  const owner = { role: "owner", host_owner: true } as const;
  const operations = new Map([
    [readFolders, true],
    [reviewFolders, true],
    [writeFolders, true],
  ]);
  expect(mayReviewFolders(operations, owner)).toBe(true);
  expect(mayReviewFolders(operations, { ...owner, host_owner: false })).toBe(false);
  expect(mayReviewFolders(operations, { ...owner, device_id: "paired-owner" })).toBe(false);
  expect(mayReviewFolders(operations, { ...owner, role: "member" })).toBe(false);
  expect(mayReviewFolders(operations, undefined)).toBe(false);
  expect(mayReviewFolders(undefined, owner)).toBe(false);
  for (const op of operations.keys()) {
    const missingOperation = new Map(operations);
    missingOperation.delete(op);
    expect(mayReviewFolders(missingOperation, owner)).toBe(false);
  }
});

it("limits draft selections to eight distinct full paths without rewriting them", () => {
  const paths = Array.from({ length: folderLimit }, (_, index) => `/tmp/studio/${index}`);
  expect(pathProblem("studio/notes", [])).toBe("absolute");
  expect(pathProblem("~/studio/notes", [])).toBe("absolute");
  expect(pathProblem("C:Notes", [])).toBe("absolute");
  expect(pathProblem("C:\\Studio\\Notes", [])).toBeUndefined();
  expect(pathProblem("\\\\studio\\notes", [])).toBeUndefined();
  expect(pathProblem("/tmp/Letter room ", [])).toBeUndefined();
  expect(pathProblem(paths[0]!, paths)).toBe("duplicate");
  expect(pathProblem("/tmp/studio/guides", paths)).toBe("limit");
  expect(visiblePath("/tmp/Letter room ")).toBe("/tmp/Letter room ");
  expect(visiblePath("/tmp/studio\u202e\nnotes")).toBe("/tmp/studio\\u202e\\u000anotes");
});

it("opens the native picker only for the injected desktop host and returns native cancellation", async () => {
  const server = { url: "http://127.0.0.1:10000", token: "fixture-owner" };
  const host = { ...server, platform: "desktop" };
  const invoke = vi.fn().mockResolvedValue(null);
  vi.stubGlobal("window", { __CHAUSAR__: host, __TAURI__: { core: { invoke } } });
  expect(isDesktopHost(server, host)).toBe(true);
  expect(folderPicker({ ...server, url: "http://127.0.0.1:10001" }, "studio")).toBeUndefined();
  expect(folderPicker({ ...server, token: "another-login" }, "studio")).toBeUndefined();
  expect(invoke).not.toHaveBeenCalled();
  expect(await folderPicker(server, "studio")?.(true)).toBeNull();
  expect(invoke).toHaveBeenCalledExactlyOnceWith("choose_channel_folder", {
    server: server.url,
    workspace: "studio",
    hindi: true,
  });
});

it("reviews exact destinations, removals, recipients, and access in English and Hindi", () => {
  const render = () =>
    renderToStaticMarkup(
      <FolderReview
        folders={[{ id: "root", name: "Host folder name", path: "/tmp/studio/New designs", available: true }]}
        removed={["/tmp/studio/Old designs"]}
        agents={[{ id: "1", name: "Asha Rao" }]}
      />,
    );
  prefs.set({ ...original, language: "en" });
  const english = render();
  expect(english).toContain("Folders these agents can read");
  expect(english).toContain("Host folder name");
  expect(english).toContain("/tmp/studio/New designs");
  expect(english).toContain("Folders agents will stop reading");
  expect(english).toContain("/tmp/studio/Old designs");
  expect(english).toContain("Asha Rao");
  expect(english).toContain("non-hidden text files");
  expect(english).toContain("The active model provider may keep a copy of file text.");
  expect(english).toContain("Shared replies may contain file text");
  prefs.set({ ...original, language: "hi" });
  const hindi = render();
  expect(hindi).toContain("चैनल में अभी मौजूद एजेंट");
  expect(hindi).toContain("Asha Rao");
  expect(hindi).toContain("मॉडल का प्रदाता फ़ाइल के टेक्स्ट की एक कॉपी रख सकता है।");
  expect(hindi).toContain("साझा किए गए जवाबों में फ़ाइल का टेक्स्ट रह सकता है");
});

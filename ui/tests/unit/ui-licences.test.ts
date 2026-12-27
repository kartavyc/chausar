import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it, expect } from "vitest";
import { uiNotices } from "../../../scripts/ui-licences.mjs";

describe("production UI notices", () => {
  it("preserves complete font, icon, runtime and additional notices in reproducible order", () => {
    const { text } = uiNotices();
    expect(text).toEqual(uiNotices().text);
    for (const name of [
      "@fontsource-variable/anek-devanagari",
      "@fontsource-variable/geist",
      "@fontsource-variable/geist-mono",
      "react-compiler-runtime",
      "lucide-react",
      "react",
      "react-dom",
      "radix-ui",
      "tslib",
    ])
      expect(text).toContain(name + "@");
    for (const credit of [
      "The Anek Project Authors",
      "The Geist Project Authors",
      "Cole Bemis",
      "Lucide Icons and Contributors",
      "Meta Platforms",
      "WorkOS",
      "Microsoft Corporation",
    ])
      expect(text).toContain(credit);
    expect(text).not.toMatch(/(?:\/Users\/|\/home\/|node_modules\/|_authToken=|https?:\/\/[^\s/]+:[^\s/]+@)/);
    expect(text).not.toContain("@playwright/test@");
  });
  it("only uses public notice text and fails closed when a licence disappears", () => {
    const root = mkdtempSync(join(tmpdir(), "private-notice-"));
    try {
      const folder = join(root, "node_modules", "demo");
      mkdirSync(folder, { recursive: true });
      const secret = "omitted-token";
      writeFileSync(
        join(root, "package-lock.json"),
        JSON.stringify({
          packages: {
            "node_modules/demo": {
              version: "1.0.0",
              resolved: "https://user:" + secret + "@example.invalid",
            },
          },
        }),
      );
      writeFileSync(
        join(folder, "package.json"),
        JSON.stringify({ name: "demo", version: "1.0.0", license: "MIT", privateSetting: secret }),
      );
      writeFileSync(join(folder, "user.license.txt"), secret);
      expect(() => uiNotices(root)).toThrow(/Missing licence/);
      writeFileSync(join(folder, "LICENSE"), "Public terms");
      const { text } = uiNotices(root);
      expect(text).toContain("Public terms");
      expect(text).not.toContain(root);
      expect(text).not.toContain(secret);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

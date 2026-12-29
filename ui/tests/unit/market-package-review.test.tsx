import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { MarketDetail, Skill } from "@/contracts";
import { librarySkills } from "@/features/market/local-skills";
import { PackageReview, PowerDetails } from "@/features/market/package-review";
import { prefs } from "@/kit/prefs";
import { said } from "@/i18n/said";

const languageBefore = prefs.get().language;
afterEach(() => prefs.set((p) => ({ ...p, language: languageBefore })));

for (const language of ["en", "hi"] as const) {
  it(`reviews the declared files and tools as inert text in ${language}`, () => {
    prefs.set((p) => ({ ...p, language }));
    const detail = {
      id: "notes",
      kind: "agent",
      title: "Notes desk",
      version: "1.0.0",
      files: [{ path: "instructions.md" }, { path: "package.sig" }],
      parts: [
        { id: "notes", kind: "mcp", title: "Orchard", version: "2.0.0", files: [{ path: "server.yaml" }] },
      ],
      about: {
        files: {
          "instructions.md": "<script>doSomething()</script>",
          "package.sig": "signed text",
          unlisted: "hidden text",
        },
        parts: {
          "mcp/notes": {
            source: "source-42",
            files: { "server.yaml": "<img src='https://fixture.invalid'>" },
          },
        },
      },
    } as unknown as MarketDetail;
    const html = renderToStaticMarkup(
      <>
        <PackageReview d={detail} links />
        <PowerDetails power={{ tools: ["mcp.orchard.lookup"] } as MarketDetail["powers"][number]} />
      </>,
    );
    expect(html).toContain(language === "hi" ? "फ़ाइलें जाँचें" : "Review files");
    expect(html).toContain(language === "hi" ? "शामिल टूल · 1" : "Included tools · 1");
    expect(html).toContain("mcp.orchard.lookup");
    expect(html).toContain("server.yaml");
    expect(html).toContain("&lt;img");
    expect(html).toContain("&lt;script&gt;");
    expect(html).not.toMatch(/<img|<script|signed text|hidden text/);
    if (language === "hi") {
      expect(said("Set up Orchard separately before installing this package.")).toContain(
        "Orchard का अलग से सेटअप",
      );
      expect(said("No tools are available. Review the server and your tool selection.")).toContain(
        "चुने हुए टूल",
      );
    }
  });
}

it("matches filenames and pending proposals only in the active workspace, excluding managed packages", () => {
  const skill = (origin: string, workspace_id = "studio") =>
    ({
      origin,
      workspace_id,
      name: "brief",
      description: "Notes",
      current: { files: [{ path: "templates/Letter.md" }] },
      proposed: { description: "Orchard रिपोर्ट" },
    }) as unknown as Skill;
  const local = ["owner", "skill-file", "agent:a", "workflow:w", "skill-teaching:s"].map((origin) =>
    skill(origin),
  );
  const all = [
    ...local,
    skill("owner", "other"),
    skill("market:skill/brief"),
    skill("playbook:p"),
    skill("chausar"),
  ];
  expect(librarySkills(all, "studio", ["letter.md", "brief"])).toEqual(local);
  expect(librarySkills(all, "studio", ["orchard", "रिपोर्ट"])).toEqual(local);
  expect(librarySkills(all, "studio", ["missing"])).toEqual([]);
});

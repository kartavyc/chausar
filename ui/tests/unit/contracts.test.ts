import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

/** Two engine types with one name become `Source` and `Source2`, and the number moves when an
 * operation is added. A type a screen needs gets a name of its own: `#[schemars(rename = "…")]`. */
describe("types a screen takes from the engine", () => {
  it("have no number behind their name", () => {
    const root = join(__dirname, "../../src");
    const taken = readdirSync(root, { recursive: true, encoding: "utf8" })
      .filter((f) => /\.tsx?$/.test(f) && !f.endsWith("contracts.ts"))
      .flatMap((f) =>
        [
          ...readFileSync(join(root, f), "utf8").matchAll(
            /import (?:type )?\{([^}]*)\} from "[^"]*contracts"/g,
          ),
        ]
          .flatMap((m) => m[1]!.match(/\b[A-Za-z]+\d+\b/g) ?? [])
          .map((name) => `${f}: ${name}`),
      );
    expect(taken).toEqual([]);
  });
});

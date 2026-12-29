import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startEngine } from "./engine";
import { expect, reviewProvider, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

// The review harness replaces the entire provider list with one loopback account.
// A release must keep its ordinary providers even if it inherits that environment.
test("the review stand-in can replace providers only in the development engine", async () => {
  const home = mkdtempSync(join(tmpdir(), "chausar-review-"));
  let requests = 0;
  const server = createServer((_req, res) => {
    requests++;
    res.writeHead(403).end();
  });
  try {
    const port = await listenLocal(server, 0);
    const world = await startEngine(0, {
      env: {
        HOME: home,
        PATH: "/usr/bin:/bin",
        CHAUSAR_KEY: "file",
        CHAUSAR_E2E_REVIEW_STAND_IN_PORT: String(port),
      },
    });
    try {
      const providers = (await world.call("providers.list")) as { id: string }[];
      const ids = providers.map((p) => p.id);
      if (process.env.CHAUSAR_TEST_RELEASE === "1") {
        expect(ids).toContain("openai");
        expect(ids).not.toContain(reviewProvider);
      } else {
        expect(ids).toEqual([reviewProvider]);
      }
      expect(requests).toBe(0);
    } finally {
      await world.kill();
      world.stop();
    }
  } finally {
    await closeLocal(server);
    rmSync(home, { recursive: true, force: true });
  }
});

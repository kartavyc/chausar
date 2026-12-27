import { createServer } from "node:http";
import { expect, test } from "./fixtures";
import { listenLocal } from "./loopback";

// The development meeting fixtures use exactly the loopback origin. No build
// may accept a different path. A packaged engine must refuse the origin too.
test("Recall rejects an untrusted endpoint before sharing credentials", async ({ fresh }) => {
  const ws = await fresh.workspace("Paper kites");
  let requests = 0;
  const server = createServer((_req, res) => {
    requests++;
    res.writeHead(401).end();
  });
  const origin = "http://127.0.0.1:" + (await listenLocal(server, 0));
  try {
    const endpoints = [origin + "/different"];
    if (process.env.CHAUSAR_TEST_RELEASE === "1") endpoints.push(origin);
    for (const base_url of endpoints) {
      await expect(
        fresh.call(
          "connections.start",
          {
            connector: "recall",
            label: "Paper kites",
            config: { base_url },
            values: { region: "local-test", token: "fictional-only" },
          },
          ws,
        ),
      ).rejects.toThrow(/Use a Recall region/);
      expect(requests).toBe(0);
    }
  } finally {
    server.close();
  }
});

import { createServer } from "node:http";
import { expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

// A development shop can serve local HTML. The packaged engine still requires
// a public product page even when the owner allows the host for other tools.
test("stock checks reject unsupported product addresses before saving or reading", async ({ fresh }) => {
  const ws = await fresh.workspace("Fictional shop");
  let reads = 0;
  const shop = createServer((_req, res) => {
    reads++;
    res.writeHead(404).end();
  });
  const host = "127.0.0.1:" + (await listenLocal(shop, 0));
  try {
    await fresh.call("settings.set", { key: "connect.private_hosts", value: [host] });
    const product = "http://" + host + "/boots?variant=red";
    const addresses = [product + "#size"];
    if (process.env.CHAUSAR_TEST_RELEASE === "1") addresses.push(product);
    for (const url of addresses) {
      await expect(
        fresh.call("watches.save", { kind: "restock", subject: "Boots", query: "RED-L", url }, ws),
      ).rejects.toThrow(/public HTTPS product page/);
      expect(await fresh.call("watches.list", {}, ws)).toEqual([]);
      expect(reads).toBe(0);
    }
  } finally {
    await closeLocal(shop);
  }
});

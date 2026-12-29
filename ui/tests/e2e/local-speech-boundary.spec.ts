import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./fixtures";

// A disposable home has no speech model. The test setting may simulate one in
// a development engine, but cannot make the shipping engine claim it is ready.
test("the test speech setting cannot replace a missing model in a packaged app", async ({ fresh }) => {
  const ws = await fresh.workspace("Local meeting");
  const status = () => fresh.call("voice.status", {}, ws);
  const initial = await status();
  expect(initial).toMatchObject({ listen: "this_computer", ready: false });
  const stub = join(fresh.home, "speech-fixture");
  writeFileSync(stub, "");
  await fresh.call("settings.set", { key: "voice.stand_in", value: stub });
  if (process.env.CHAUSAR_TEST_RELEASE === "1") {
    expect(await status()).toEqual(initial);
  } else {
    expect(await status()).toMatchObject({ ready: true, missing: [] });
  }
  await fresh.call("settings.set", { key: "voice.stand_in", value: null });
  expect(await status()).toEqual(initial);
});

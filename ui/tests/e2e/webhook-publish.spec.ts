import { createHmac } from "node:crypto";
import type { Agent, WebRoutine } from "../../src/contracts";
import { test, expect } from "./fixtures";

test.use({ trace: "off" });

test("a delayed switch-on cannot restore broader filters after a second owner window publishes", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Parcel desk");
  const [agent] = (await app.call("agents.list", {}, ws)) as Agent[];
  const draft = (await app.call(
    "routines.webhook_draft",
    {
      title: "New parcels",
      agent_id: agent!.id,
      prompt: "Summarise this arrival.",
      check: "signature",
      only: [{ path: "type", equals: "parcel.arrived" }],
    },
    ws,
  )) as WebRoutine;
  const { id, path } = draft;
  const { secret } = (await app.call(
    "workflows.hook_secret",
    { workflow_id: id, node_id: "incoming_event" },
    ws,
  )) as { secret: string };
  // A previously published version can be deliberately restored in the full editor.
  // The simple routine screen only activates the latest reviewed definition.
  await app.call("workflows.publish", { id, hash: draft.hash }, ws);
  await app.call("workflows.pause", { id }, ws);
  let release: (() => void) | undefined;
  let answered = false;
  let errorCode: string | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let held: number | string | undefined;
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "workflows.publish") {
        held = req.id;
        release = () => server.send(raw);
      } else server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(raw.toString());
      if (held !== undefined && frame.id === held) {
        errorCode = frame.error?.code;
        answered = true;
      }
      socket.send(raw);
    });
  });
  await app.open(page, `/routines?show=apps&event=${id}`, ws);
  const dialog = page.getByRole("dialog", { name: "New parcels" });
  const activate = dialog.getByRole("button", { name: "Switch on" });
  await expect(activate).toBeEnabled();
  // The first window already clicked when the other owner saves and publishes a narrower rule.
  await activate.click();
  await expect.poll(() => !!release).toBe(true);
  const [configured] = (await app.call("routines.webhooks", {}, ws)) as WebRoutine[];
  const stricter = (await app.call(
    "routines.webhook_draft",
    {
      ...configured!.draft,
      only: [...draft.draft.only!, { path: "city", equals: "Pune" }],
    },
    ws,
  )) as WebRoutine;
  await app.call("workflows.publish", { id, hash: stricter.hash }, ws);
  release!();
  await expect.poll(() => answered).toBe(true);
  const send = async (city: string) => {
    const body = JSON.stringify({ type: "parcel.arrived", city });
    const time = Math.floor(Date.now() / 1000);
    const mac = createHmac("sha256", secret).update(`${time}.${body}`).digest("hex");
    const response = await fetch(app.url + path, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        "x-chausar-signature": `t=${time},v1=${mac}`,
        "idempotency-key": city,
      },
      body,
    });
    return response.json();
  };
  expect(await send("Mysuru")).toMatchObject({ filtered: true });
  expect(await send("Pune")).toMatchObject({ run_id: expect.any(String) });
  expect(errorCode).toBe("conflict");
  await expect(dialog.getByText("Listening", { exact: true })).toBeVisible();
});

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import type {
  Asset,
  AssetList,
  Brand,
  CalendarEntry,
  Conversation,
  Generation,
  McpServer,
  Receipt,
} from "../../src/contracts";
import { campaignServices, prints } from "./campaign-services";
import { expect, KEYS, test } from "./fixtures";

const files = [
  ["instagram/edition-instagram_portrait.jpg", 1350],
  ["instagram/edition-instagram_story.jpg", 1920],
  ["instagram/process-instagram_story.mp4", 1920],
] as const;

const hash = (bytes: Buffer) => createHash("sha256").update(bytes).digest("hex");

test("one researched brief carries original footage and a single Higgsfield order into reviewed campaign exports", async ({
  fresh: app,
  page,
}, info) => {
  test.setTimeout(150_000);
  const media = prints(info.outputPath("press.mp4"));
  const service = await campaignServices(media.print);
  try {
    const brand = "Copper Leaf";
    const ws = await app.workspace(brand);
    const call = (op: string, input = {}) => app.call(op, input, ws);
    const generations = () => call("content.generations") as Promise<Generation[]>;
    const library = async () => ((await call("content.assets")) as AssetList).assets;
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const dialog = page.getByRole("dialog");
    const downloadHash = async () => {
      const download = page.waitForEvent("download");
      await dialog.getByRole("button", { name: "Download" }).click();
      return hash(await readFile(await (await download).path()));
    };
    const kit = (await call("content.brand_save", {
      kit: {
        name: brand,
        voice: "Quiet and precise",
        colours: [
          { role: "primary", hex: "#17464a" },
          { role: "background", hex: "#f9e4b5" },
        ],
      },
    })) as Brand;
    const upload = async (name: string, bytes: Buffer) =>
      (
        (await call("content.asset_import", {
          name,
          base64: bytes.toString("base64"),
          rights: { licence: "owned", uses: ["social"], attribution: "Copper Leaf press" },
        })) as { asset: Asset }
      ).asset;
    const clip = await upload("press.mp4", media.footage);
    const ref = await upload("frame.png", media.reference);

    const { chat, explore, row, source, hook } =
      await test.step("Review the Atria search in chat", async () => {
        await app.call("providers.connect", { id: "openai", key: KEYS.good });
        const server = (await call("mcp.add", {
          name: "Atria",
          transport: { kind: "http", url: service.base + "/mcp" },
        })) as McpServer;
        const checked = (await call("mcp.test", { id: server.id })) as McpServer;
        const name = checked.tools.find((tool) => tool.name === "search_ads")!.tool;
        await call("mcp.classify", { id: server.id, tool: name, effect: "fetch" });
        const chat = (await call("conversations.create", { title: "Print references" })) as Conversation;
        const when = "Find geometric prints for Copper Leaf";
        app.ai.turns.push({
          when,
          steps: [
            () => ({ tool: { name, input: { query: "geometric prints" } } }),
            () => ({ text: "Review the sources before choosing a direction." }),
          ],
        });
        await app.open(page, "/chat/" + chat.id, ws);
        const message = page.locator("textarea[data-message]").last();
        await message.fill(when);
        await message.press("Enter");
        const explore = page.getByRole("button", { name: /Explore 2 rows/ });
        await explore.click({ timeout: 15000 });
        const table = page.getByRole("table", { name: "External data from Atria" });
        const row = table.getByRole("row").filter({ hasText: "/prints/41" });
        const source = await row.getByText(/^https:/).innerText();
        expect(source).toBe("https://ads.example.invalid/prints/41");
        const hook = await row.getByText(/^Frame/).innerText();
        expect(service.searches).toMatchObject([
          { name: "search_ads", arguments: { query: "geometric prints" } },
        ]);
        expect(hook).toBe("Frame the warm shapes in teal");
        await page.screenshot({ path: info.outputPath("research.png") });

        return { chat, explore, row, source, hook };
      });

    const { order, prompt, print } =
      await test.step("Review the price, order once and inspect the returned print", async () => {
        // Both the free credential check and paid adapter must point at our server before connecting.
        const key = "content.provider.higgsfield.base_url";
        await app.call("settings.set", { key, value: service.base });
        expect(await app.call("settings.get", { key })).toBe(service.base);
        const { connection_id } = (await call("connections.start", {
          connector: "higgsfield",
          config: { base_url: service.base },
        })) as { connection_id: string };
        await call("connections.finish", { connection_id, values: { token: service.token } });
        const prompt = brand + " print. " + hook;
        const sent: unknown[] = [];
        page.on("websocket", (socket) =>
          socket.on("framesent", ({ payload }) => {
            const { op, input } = JSON.parse(String(payload));
            if (op === "content.generate" || op === "content.generate_quote") sent.push({ op, input });
          }),
        );
        await page.goto(app.url + "/content?view=generations");
        await button("Make with AI").click();
        await expect(dialog.getByRole("combobox", { name: "Made by" })).toContainText("Higgsfield");
        await dialog.getByRole("textbox", { name: "What to make" }).fill(prompt);
        await dialog.getByRole("combobox", { name: "Shape" }).click();
        await page.getByRole("option", { name: /4:5/ }).click();
        await dialog.getByRole("checkbox", { name: ref.name }).click();
        await button("See the price").click();
        const price = dialog.getByRole("status");
        await expect(price).toContainText("The price is not known");
        await expect(price).toContainText(service.model);
        await expect(price).toContainText("Nothing is sent until you agree");
        const input = {
          provider: "higgsfield",
          kind: "image",
          prompt,
          refs: [ref.id],
          aspect: "4:5",
          count: 1,
        };
        expect(sent).toMatchObject([{ op: "content.generate_quote", input }]);
        expect(service.requests).toEqual([service.probe]);
        expect(await generations()).toEqual([]);
        await page.screenshot({ path: info.outputPath("quote.png") });
        await button("Agree and make it").click();
        await expect(button("Open results")).toBeVisible({ timeout: 25000 });
        const orders = await generations();
        expect(orders).toHaveLength(1);
        const order = orders[0]!;
        expect(order).toMatchObject({
          state: "done",
          provider_job_id: service.job,
          charge: { source: "provider", amount: service.charge },
          quote: { provider: "higgsfield", paid: true, model: service.model, amount: null },
        });
        expect(sent).toMatchObject([
          { op: "content.generate_quote", input },
          { op: "content.generate", input: { ...input, confirm_cost: true, expected_quote: order.quote } },
        ]);
        expect(service.orders).toEqual([
          {
            key: order.id,
            body: {
              prompt,
              aspect_ratio: "4:5",
              image_reference_url: "data:image/png;base64," + media.reference.toString("base64"),
            },
          },
        ]);
        expect(order.asset_ids).toHaveLength(1);
        const print = (await library()).find((a) => a.id === order.asset_ids[0])!;
        await button("Open results").click();
        const image = dialog.getByRole("img", { name: print.name });
        await expect(image).toHaveAttribute("src", /^blob:/);
        await image.evaluate((el: HTMLImageElement) => el.decode());
        expect(await image.evaluate((el: HTMLImageElement) => [el.naturalWidth, el.naturalHeight])).toEqual([
          384, 480,
        ]);
        expect(await downloadHash()).toBe(hash(media.print));
        await page.screenshot({ path: info.outputPath("print.png") });
        await page.keyboard.press("Escape");
        return { order, prompt, print };
      });

    // An owner carries the reviewed source into the brief. The planner sees both the new
    // print and the original footage, and refers to them by their indices in that brief.
    const direction = hook + " · Atria " + source;
    const concept = "From the press to the frame";
    const caption = "Visit the press this Saturday";
    const { id, path, pieces } =
      await test.step("Plan and revise a campaign from the selected sources", async () => {
        app.ai.asked = [];
        app.ai.turns.push({
          when: "Plan a marketing campaign",
          steps: [
            () => ({
              text: JSON.stringify({
                concept,
                key_messages: ["Small edition on paper"],
                hooks: [hook],
                storyboard: [
                  { description: "Pan across the colour blocks", asset_index: 1 },
                  { description: "Finish on the framed print", asset_index: 0 },
                ],
                pieces: [
                  {
                    title: "Edition",
                    kind: "image",
                    template: "photo_headline",
                    channel: "instagram",
                    headline: "Print weekend",
                    asset_index: 0,
                    post_text: "See the new edition",
                  },
                  {
                    title: "Process",
                    kind: "video",
                    channel: "instagram",
                    shots: [0, 1],
                    post_text: "Watch the colours move",
                  },
                ],
              }),
            }),
          ],
        });
        await page.goto(app.url + "/content?view=projects");
        await button("New").click();
        await page.getByRole("menuitem", { name: "Campaign" }).click();
        await dialog.getByLabel("Name", { exact: true }).fill("Print weekend");
        await dialog.getByLabel("What it is for").fill("Fill the print workshop");
        await dialog.getByLabel("Who it is for").fill("Local print collectors");
        await dialog.getByLabel("Tone").fill(direction);
        await dialog.getByLabel("Starts on").fill("2027-05-22");
        await expect(dialog.getByRole("combobox", { name: "Brand kit" })).toContainText(brand);
        await dialog.getByRole("checkbox", { name: print.name }).click();
        await dialog.getByRole("checkbox", { name: clip.name }).click();
        await button("Start the campaign").click();
        await expect(page).toHaveURL(/\/content\/projects\/prj_/);
        const path = new URL(page.url()).pathname;
        const id = path.split("/").pop()!;
        await button("Draft a plan").click();
        await expect(page.getByText(concept, { exact: true })).toBeVisible({ timeout: 20000 });
        const planRequests = app.ai.asked.filter((r) =>
          JSON.stringify(r.input).includes("Plan a marketing campaign"),
        );
        expect(planRequests).toHaveLength(1);
        for (const value of [direction, brand, "Quiet and precise", "0: " + print.name, "1: " + clip.name])
          expect(JSON.stringify(planRequests[0]!.input)).toContain(value);
        const pieces = page.getByRole("region", { name: "Campaign assets" });
        await pieces.getByRole("button", { name: "Caption and date" }).first().click();
        await dialog.getByLabel("Post text").fill(caption);
        await dialog.getByRole("button", { name: "Save", exact: true }).click();
        await expect(pieces).toContainText(caption);
        await button("Change shot 1").click();
        await expect(dialog.getByRole("checkbox", { name: clip.name })).toBeChecked();
        await dialog.getByLabel("What it shows").fill("Pan from teal to orange");
        await dialog.getByRole("button", { name: "Save", exact: true }).click();
        await expect(page.getByRole("region", { name: "Storyboard" })).toContainText(
          "Pan from teal to orange",
        );
        return { id, path, pieces };
      });

    const reviewed = await test.step("Inspect and approve the two pictures and film", async () => {
      await button("Create assets").click();
      const previews = pieces.getByRole("button", { name: /^Preview / });
      await expect(previews).toHaveCount(3, { timeout: 60000 });
      const reviewed = new Map<string, string>();
      await previews.first().click();
      for (const [index, [file, height]] of files.entries()) {
        if (index) await dialog.getByRole("button", { name: "Next" }).click();
        if (file.endsWith(".mp4")) {
          const video = dialog.locator("video");
          await video.evaluate(async (el: HTMLVideoElement) => {
            el.muted = true;
            await el.play();
          });
          await expect
            .poll(() => video.evaluate((el: HTMLVideoElement) => el.currentTime))
            .toBeGreaterThan(0);
          expect(await video.evaluate((el: HTMLVideoElement) => [el.videoWidth, el.videoHeight])).toEqual([
            1080,
            height,
          ]);
        } else {
          await expect
            .poll(() =>
              dialog.locator("img").evaluate((el: HTMLImageElement) => [el.naturalWidth, el.naturalHeight]),
            )
            .toEqual([1080, height]);
        }
        // Compare the individual proof download with the ZIP and library after restart.
        reviewed.set(file, await downloadHash());
        await page.screenshot({ path: info.outputPath("proof-" + index + ".png") });
        await dialog.getByRole("button", { name: "Approve", exact: true }).click();
        await expect(dialog.getByText("Approved", { exact: true })).toBeVisible();
      }
      await page.keyboard.press("Escape");
      return reviewed;
    });

    await test.step("Restart and compare the ZIP with the proofs and library provenance", async () => {
      const calendar = () => call("content.campaign_calendar", { id }) as Promise<CalendarEntry[]>;
      const pack = page.getByRole("region", { name: "Campaign ZIP" });
      await expect(pack).toContainText("3 of 3 files ready");
      const approved = await calendar();
      await page.goto("about:blank");
      await app.kill();
      await app.restart();
      await app.open(page, path, ws);
      await expect(pack).toContainText("3 of 3 files ready");
      expect(await calendar()).toEqual(approved);
      expect(await call("content.project_get", { id })).toMatchObject({
        brand_id: kit.id,
        body: {
          brief: { tone: direction, asset_ids: [print.id, clip.id] },
          plan: { concept, hooks: [hook] },
          storyboard: [{ asset_id: clip.id, description: "Pan from teal to orange" }, { asset_id: print.id }],
          pieces: [{ post_text: caption, slots: { photo: print.id } }, { shots: ["s1", "s2"] }],
        },
      });
      await pack.getByRole("button", { name: "Create ZIP" }).click();
      const handoff = page.waitForEvent("download");
      await pack.getByRole("button", { name: "Download ZIP" }).click();
      const zip = info.outputPath("campaign.zip");
      await (await handoff).saveAs(zip);
      const unzip = (...args: string[]) => execFileSync("unzip", args, { maxBuffer: 16 * 1024 * 1024 });
      expect(unzip("-Z1", zip).toString().trim().split("\n").sort()).toEqual(
        [...files.map(([file]) => file), "calendar.csv", "README.txt"].sort(),
      );
      const csv = unzip("-p", zip, "calendar.csv").toString();
      const notes = unzip("-p", zip, "README.txt").toString();
      expect(notes).toContain(concept);
      expect(notes).toContain("Copper Leaf press");
      const assets = await library();
      const find = (id: string) => assets.find((a) => a.id === id);
      expect(find(ref.id)).toMatchObject({ sha256: hash(media.reference), rights: { licence: "owned" } });
      expect(find(clip.id)).toMatchObject({ sha256: hash(media.footage), rights: { licence: "owned" } });
      expect(find(print.id)).toMatchObject({
        sha256: hash(media.print),
        rights: { licence: "generated" },
        provenance: {
          origin: "generated",
          synthetic: true,
          generation_id: order.id,
          provider: "higgsfield",
          model: service.model,
          prompt,
          derived_from: [ref.id],
        },
      });
      expect(assets.find((a) => a.mime === "application/zip")).toMatchObject({
        sha256: hash(await readFile(zip)),
        provenance: { project_id: id, origin: "rendered" },
      });
      const proofs = approved.flatMap((entry) => Object.values(entry.proofs));
      expect(proofs).toHaveLength(files.length);
      for (const [index, [file, height]] of files.entries()) {
        const proof = proofs[index]!;
        const render = proof.render!;
        const video = file.endsWith(".mp4");
        expect(proof.state).toBe("approved");
        expect(render).toMatchObject({
          state: "done",
          project_id: proof.project_id,
          project_version: proof.version,
        });
        expect(await call("content.project_get", { id: proof.project_id })).toMatchObject({
          parent_id: id,
          brand_id: kit.id,
          state: "approved",
          version: proof.version,
        });
        expect(hash(unzip("-p", zip, file))).toBe(reviewed.get(file));
        expect(find(render.asset_id!)).toMatchObject({
          width: 1080,
          height,
          sha256: reviewed.get(file),
          provenance: {
            origin: "rendered",
            project_id: proof.project_id,
            render_id: render.id,
            synthetic: true,
            derived_from: video ? [clip.id, print.id].sort() : [print.id],
          },
        });
        expect(csv).toContain(file + "," + (video ? "Watch the colours move" : caption));
        expect(notes).toContain(file + ": contains AI-generated material");
      }
      expect(await call("social.month", { month: "2027-05" })).toMatchObject({ posts: [] });
    });

    await test.step("Reconcile the provider job, receipt and spend without repeating any request", async () => {
      expect(await generations()).toEqual([order]);
      const receipts = (await call("receipts.list")) as Receipt[];
      expect(receipts.filter((r) => r.tool === "content.generate")).toMatchObject([
        {
          id: order.receipt_id,
          key: "content-gen:" + order.id,
          attempts: 1,
          state: "confirmed",
          request: { prompt, refs: [ref.id], quote: order.quote },
          response: { job_id: service.job },
        },
      ]);
      expect(await call("content.spend")).toMatchObject({
        actual: [service.charge],
        estimates: [],
        outstanding: 0,
        unpriced: 0,
      });
      await page.goto(app.url + "/content?view=generations");
      await expect(page.getByRole("region", { name: "Generation costs" })).toContainText("0.17 USD");
      await button("Receipt").click();
      const receipt = page.getByRole("complementary", { name: "Details" });
      await expect(receipt).toContainText(service.job);
      await expect(receipt).toContainText(prompt);
      await expect(receipt.getByText("Charged $0.17 USD", { exact: true })).toBeVisible();
      await expect(receipt.getByText("No estimate", { exact: true })).toBeVisible();
      await page.screenshot({ path: info.outputPath("receipt.png") });
      await page.goto(app.url + "/chat/" + chat.id);
      await explore.click();
      await expect(row).toContainText(hook);
      expect(service.searches).toHaveLength(1);
      expect(service.requests).toEqual([
        service.probe,
        "POST /" + service.model,
        service.status,
        "GET /print.png",
      ]);
    });
  } finally {
    service.close();
  }
});

import { createServer } from "node:http";
import type { Agent, Conversation, Message, Provider } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";
import { syntheticSpeech } from "./synthetic-speech";

test("Voice mode sends the WAV with its transcript only while this call has permission", async ({
  fresh,
  page,
}) => {
  const model = "studio/listener";
  const calls: { model: string; messages: { role: string; content: unknown }[] }[] = [];
  const server = createServer(async (request, response) => {
    if (request.method === "GET" && request.url === "/v1/models") {
      response
        .writeHead(200, { "content-type": "application/json" })
        .end(JSON.stringify({ data: [{ id: model, input_modalities: ["text", "audio"] }] }));
      return;
    }
    if (request.method !== "POST" || request.url !== "/v1/chat/completions") {
      response.writeHead(404).end();
      return;
    }
    let raw = "";
    for await (const part of request) raw += part;
    calls.push(JSON.parse(raw));
    const reply = { model, choices: [{ index: 0, delta: { content: "Ready." }, finish_reason: "stop" }] };
    response
      .writeHead(200, { "content-type": "text/event-stream" })
      .end(`data: ${JSON.stringify(reply)}\n\ndata: [DONE]\n\n`);
  });
  const port = await listenLocal(server, 0);
  try {
    const ws = await fresh.workspace("Rehearsal");
    const provider = (await fresh.call(
      "providers.add",
      {
        name: "Listening desk",
        base_url: `http://127.0.0.1:${port}/v1`,
        test_model: model,
      },
      ws,
    )) as Provider;
    const agent = (await fresh.call(
      "agents.create",
      {
        name: "Mira",
        provider_id: provider.id,
        model,
        wait_for_ai: true,
      },
      ws,
    )) as Agent;
    const chat = (await fresh.call("conversations.create", { agent_ids: [agent.id] }, ws)) as Conversation;
    calls.length = 0;
    const speech = await syntheticSpeech(page);
    await fresh.open(page, "/chat/" + chat.id, ws);
    const open = page.getByRole("button", { name: "Voice mode", exact: true });
    await open.click();
    const dialog = page.getByRole("dialog", { name: "Voice mode" });
    const share = dialog.getByRole("checkbox", {
      name: /Send audio with each transcript to Listening desk \(studio\/listener\)/,
    });
    await expect(share).toBeVisible();
    await expect(share).not.toBeChecked();
    await share.check();
    await dialog.getByRole("button", { name: "Start talking" }).click();
    const revoke = dialog.getByRole("button", { name: /Send only transcripts/ });
    await expect(revoke).toBeVisible();
    await expect(dialog.getByRole("status")).toHaveText("Listening");
    const first = "Check the blue parcel.";
    await speech.speak(first);
    await expect.poll(speech.state).toMatchObject({ speaking: ["Ready."] });
    expect(calls).toHaveLength(1);
    expect(calls[0]?.model).toBe(model);
    const parts = calls[0]!.messages.filter((m) => m.role === "user").at(-1)?.content;
    expect(parts).toEqual([
      { type: "text", text: expect.stringContaining(first) },
      { type: "input_audio", input_audio: { format: "wav", data: expect.any(String) } },
    ]);
    const wav = Buffer.from((parts as { input_audio: { data: string } }[])[1]!.input_audio.data, "base64");
    expect(wav.toString("ascii", 0, 4)).toBe("RIFF");
    expect(wav.readUInt32LE(24)).toBe(16000);
    expect(wav.readUInt32LE(40)).toBe(wav.length - 44);
    expect(wav.subarray(44).some((byte) => byte !== 0)).toBe(true);

    await revoke.click();
    await speech.next();
    await expect(dialog.getByRole("status")).toHaveText("Listening");
    const second = "Check the green parcel.";
    await speech.speak(second);
    await expect.poll(speech.state).toMatchObject({ speaking: ["Ready.", "Ready."] });
    expect(calls).toHaveLength(2);
    expect(JSON.stringify(calls[1])).toContain(second);
    expect(JSON.stringify(calls[1])).not.toMatch(/input_audio|UklGR/);
    const history = (await fresh.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
    expect(history.filter((m) => m.sender.kind === "owner").map((m) => m.parts)).toEqual(
      [second, first].map((text) => [{ type: "text", text }]),
    );
    expect(JSON.stringify(history)).not.toContain("UklGR");
    await dialog.getByRole("button", { name: "End", exact: true }).click();
    await open.click();
    await expect(share).toBeVisible();
    await expect(share).not.toBeChecked();
  } finally {
    await closeLocal(server);
  }
});

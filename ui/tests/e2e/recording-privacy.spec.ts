import { readFileSync } from "node:fs";
import type { WebSocketRoute } from "@playwright/test";
import { expect, test } from "./fixtures";
import { caller } from "./seed";

for (const language of ["en", "hi"] as const) {
  test(`the original desktop reader manages local audio after losing chat access (${language})`, async ({
    app,
    page,
  }) => {
    const text =
      language === "hi"
        ? {
            saved: "सेव की गई मीटिंग",
            library: "मीटिंग की रिकॉर्डिंग",
            download: "WAV डाउनलोड करें",
            remove: "रिकॉर्डिंग मिटाएँ",
            confirm: "हमेशा के लिए मिटाएँ",
            cancel: "रद्द करें",
            back: "पीछे",
            offline: "इस लॉगिन की रिकॉर्डिंग खोलने से पहले दोबारा जुड़ें और लॉगिन की पुष्टि करें।",
            damaged: "सहेजा गया ऑडियो अधूरा या खराब है। आप फिर भी रिकॉर्डिंग मिटा सकते हैं।",
            deleted: "रिकॉर्डिंग इस डिवाइस से मिटा दी गई।",
          }
        : {
            saved: "Saved meetings",
            library: "Meeting recordings",
            download: "Download WAV",
            remove: "Delete recording",
            confirm: "Delete permanently",
            cancel: "Cancel",
            back: "Back",
            offline: "Reconnect to confirm this login before opening its local recordings.",
            damaged: "The saved audio is incomplete or damaged. You can still delete the recording.",
            deleted: "Recording deleted from this device.",
          };
    const ws = await app.workspace("Synthetic recording room");
    const { id: chat } = (await app.call("conversations.create", { title: "Review room" }, ws)) as {
      id: string;
    };
    const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as {
      code: string;
    };
    const paired = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code, name: "Synthetic recorder" }),
    });
    expect(paired.ok).toBe(true);
    const { ok: reader } = (await paired.json()) as { ok: { token: string; device_id: string } };
    const read = caller(app.url, reader.token);
    await expect(read("conversations.get", { id: chat }, ws)).resolves.toMatchObject({ id: chat });

    await page.addInitScript(
      ({ url, token, ws, language }) => {
        Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
        sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, ws);
        localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
      },
      { url: app.url, token: reader.token, ws, language },
    );
    let offline = false;
    let active: WebSocketRoute | undefined;
    const unexpected: string[] = [];
    await page.routeWebSocket("**/rpc", (socket) => {
      if (offline) return socket.close();
      active = socket;
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        const { op, input } = JSON.parse(raw.toString());
        if (
          input?.id === chat ||
          input?.conversation_id === chat ||
          /^(meetings|voice|messages)\./.test(op ?? "")
        ) {
          unexpected.push(op);
        }
        server.send(raw);
      });
    });
    await page.setViewportSize({ width: 1240, height: 820 });
    await page.goto(app.url + "/settings/privacy");
    const open = page.getByRole("button", { name: text.saved, exact: true });
    await expect(open).toBeVisible();
    const scope = JSON.stringify(["desktop", ws, reader.device_id]);
    const other = JSON.stringify(["desktop", ws, "owner"]);
    const started = 1_700_000_000_000;
    await page.evaluate(
      async ({ scope, other, started }) => {
        await new Promise<void>((resolve, reject) => {
          const open = indexedDB.open("chausar.meetings", 1);
          open.onerror = () => reject(open.error);
          open.onsuccess = () => {
            const db = open.result;
            const tx = db.transaction(["meetings", "audio"], "readwrite");
            for (const entry of [
              { scope, id: "same", title: "Fictional field notes" },
              { scope: other, id: "same", title: "Other reader only" },
              { scope, id: "damaged", title: "Incomplete clip" },
              { scope, id: "online", title: "Private online notes", online: true, bytes: 0 },
            ]) {
              tx.objectStore("meetings").put({
                started,
                finished: true,
                revision: 1,
                bytes: 4,
                notes: "Synthetic transcript",
                heard: 0,
                ...entry,
              });
              if (entry.id === "same")
                tx.objectStore("audio").put(
                  new Blob([new Uint8Array(entry.scope === scope ? [1, 2, 3, 4] : [5, 6, 7, 8])]),
                  [entry.scope, entry.id, 4],
                );
            }
            tx.oncomplete = () => {
              db.close();
              resolve();
            };
            tx.onabort = () => {
              db.close();
              reject(tx.error);
            };
          };
        });
      },
      { scope, other, started },
    );

    await app.call("devices.set_agents", { id: reader.device_id, workspace_id: ws, agents: {} }, ws);
    await expect(read("conversations.get", { id: chat }, ws)).rejects.toThrow();
    // A fresh connection sees the reduced grant before the local library opens.
    await page.reload();
    await open.click();
    const library = page.getByRole("dialog", { name: text.library });
    const action = (name: string) => library.getByRole("button", { name, exact: true });
    const recording = action("Fictional field notes");
    await expect(recording).toBeVisible();
    await expect(library).not.toContainText(/Other reader only|Private online notes|Synthetic transcript/);
    await action("Incomplete clip").click();
    await action(text.download).click();
    await expect(library.getByRole("alert")).toHaveText(text.damaged);
    await action(text.back).click();

    await recording.click();
    const download = page.waitForEvent("download");
    await action(text.download).click();
    const file = await download;
    expect(file.suggestedFilename()).toBe(`meeting-${started}.wav`);
    const wav = readFileSync(await file.path());
    expect(wav.toString("ascii", 0, 4)).toBe("RIFF");
    expect(wav.readUInt32LE(40)).toBe(4);
    expect([...wav.subarray(44)]).toEqual([1, 2, 3, 4]);

    await action(text.remove).click();
    await action(text.cancel).click();
    await expect(action(text.confirm)).toHaveCount(0);
    await action(text.remove).click();
    offline = true;
    await active!.close();
    await expect(library).toHaveCount(0);
    await expect(page.getByText(text.offline, { exact: true })).toBeVisible();
    offline = false;
    await page.evaluate(() => window.dispatchEvent(new Event("online")));
    await open.click();
    await recording.click();
    await action(text.remove).click();
    await action(text.confirm).click();
    await expect(library.getByRole("status").filter({ hasText: text.deleted })).toBeVisible();
    await expect(action("Incomplete clip")).toBeVisible();
    await expect(recording).toHaveCount(0);

    const remaining = await page.evaluate(
      async ({ scope, other }) =>
        new Promise<unknown[]>((resolve, reject) => {
          const open = indexedDB.open("chausar.meetings", 1);
          open.onerror = () => reject(open.error);
          open.onsuccess = () => {
            const db = open.result;
            const tx = db.transaction(["meetings", "audio"]);
            const requests = [
              tx.objectStore("meetings").count([scope, "same"]),
              tx.objectStore("audio").count([scope, "same", 4]),
              tx.objectStore("meetings").count([other, "same"]),
              tx.objectStore("audio").count([other, "same", 4]),
            ];
            tx.oncomplete = () => {
              db.close();
              resolve(requests.map((request) => request.result));
            };
            tx.onabort = () => {
              db.close();
              reject(tx.error);
            };
          };
        }),
      { scope, other },
    );
    expect(remaining).toEqual([0, 0, 1, 1]);
    expect(unexpected).toEqual([]);
  });
}

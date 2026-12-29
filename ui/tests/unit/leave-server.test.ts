import { afterEach, expect, it, vi } from "vitest";

const host = { url: "http://127.0.0.1:4812", token: "fixture-native", platform: "desktop" };
const joined = { url: "http://127.0.0.1:4813", token: "fixture-joined" };
const device = "dev_sample";
const review = {
  device_id: device,
  member_name: "Mina",
  linked: true,
  devices: 2,
  invitations: 1,
  client_keys: 0,
  revision: "a".repeat(64),
};

async function desktop() {
  const disk = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => disk.get(key) ?? null,
    setItem: (key: string, value: string) => disk.set(key, value),
    removeItem: (key: string) => disk.delete(key),
  });
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      location: new URL("http://tauri.localhost/"),
      history: { state: null },
      __CHAUSAR__: host,
    }),
  );
  const post = vi.fn().mockImplementation(async () => Response.json({ ok: review }));
  vi.stubGlobal("fetch", post);
  const api = await import("@/engine/servers");
  const { reviewLeave } = await import("@/shell/leave-server");
  const native = api.addServer(host);
  const server = api.addServer(joined);
  return { ...api, post, disk, server, native, reviewLeave };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

it("review can be abandoned and never sends a target identity or credentials to another address", async () => {
  const { reviewLeave, post, server, native, servers } = await desktop();
  await reviewLeave(server, device);
  expect(post).toHaveBeenCalledExactlyOnceWith(
    server.url + "/api/op/devices.preview_leave_server",
    expect.objectContaining({
      method: "POST",
      body: "{}",
      redirect: "error",
      cache: "no-store",
      credentials: "omit",
    }),
  );
  expect(servers.get().servers).toEqual([native, server]);
  await expect(reviewLeave(server, "dev_wrong")).rejects.toThrow();
  expect(post).toHaveBeenCalledTimes(2);
});

it("only the exact active saved login may confirm, including changes before a storage event", async () => {
  const { reviewLeave, post, server, disk, servers, addServer } = await desktop();
  const plan = await reviewLeave(server, device);
  const before = servers.get();
  disk.set("chausar.servers", JSON.stringify({ ...before, current: null }));
  await expect(plan.leave()).rejects.toThrow();
  disk.set("chausar.servers", JSON.stringify(before));
  const next = addServer({ ...joined, token: "fixture-replacement" });
  await expect(plan.leave()).rejects.toThrow();
  expect(servers.get().servers).toContainEqual(next);
  expect(post).toHaveBeenCalledTimes(1);
});

it("does not equate a lost reply, stale grant, revoked token or malformed reply with membership ending", async () => {
  const { reviewLeave, post, server, servers, native } = await desktop();
  const plan = await reviewLeave(server, device);
  post.mockRejectedValueOnce(new Error("offline"));
  await expect(plan.leave()).rejects.toThrow();
  for (const status of [401, 409, 200]) {
    post.mockResolvedValueOnce(Response.json({ ok: {} }, { status }));
    expect(await plan.leave()).toBe(status === 409 ? "changed" : "unconfirmed");
    expect(servers.get().servers).toEqual([native, server]);
  }
  const again = await reviewLeave(server, device);
  post.mockResolvedValueOnce(Response.json({ ok: { ok: true } }));
  expect(await again.leave()).toBe("left");
  expect(post).toHaveBeenLastCalledWith(
    server.url + "/api/op/devices.leave_server",
    expect.objectContaining({
      body: JSON.stringify({ revision: review.revision }),
      headers: expect.objectContaining({ Authorization: "Bearer " + server.token }),
    }),
  );
  expect(servers.get().servers).toEqual([native]);
});

it("a late success cannot forget a replacement login", async () => {
  const { reviewLeave, post, server, servers, addServer } = await desktop();
  const plan = await reviewLeave(server, device);
  post.mockImplementationOnce(async () => {
    addServer({ ...joined, token: "fixture-replacement" });
    return Response.json({ ok: { ok: true } });
  });
  await plan.leave();
  expect(servers.get().servers.at(-1)?.token).toBe("fixture-replacement");
});

it("leaving a separate login keeps the host and a second identity at the same server", async () => {
  const { reviewLeave, post, server, servers, native, windowComputer, currentServer } = await desktop();
  const first = { ...server, login: { key: "first", number: 1 } };
  const second = {
    ...server,
    id: "login/second",
    token: "fixture-sibling",
    login: { key: "second", number: 2 },
  };
  servers.set({ servers: [native, first, second], current: null });
  windowComputer.set({ selected: first });
  const plan = await reviewLeave(first, device);
  post.mockResolvedValueOnce(Response.json({ ok: { ok: true } }));
  expect(await plan.leave()).toBe("left");
  expect(servers.get().servers).toEqual([native, second]);
  expect(currentServer(servers.get())).toBeNull();
});

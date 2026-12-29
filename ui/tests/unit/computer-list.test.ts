import { describe, expect, it } from "vitest";
import type { Server } from "@/engine/servers";
import { availableComputers, previousAddress } from "@/features/agents/computer-list";

const computer = (url: string, token: string, name = "This computer"): Server => ({
  id: new URL(url).host,
  name,
  token,
  url,
});
const host = computer("http://127.0.0.1:53001", "a".repeat(64));
const stale = Array.from({ length: 21 }, (_, i) =>
  computer(
    "http://" + ["localhost", "127.0.0.1", "[::1]"][i % 3] + ":" + (52110 + i),
    i % 2 ? host.token : i.toString(16).padStart(64, "0"),
  ),
);

describe("saved desktop computers", () => {
  it("leaves previous ports intact but gives none a read, search or shortcut slot", () => {
    const saved = Object.freeze([...stale, host]);
    expect(availableComputers(saved, host, false)).toEqual([host]);
    expect(saved).toEqual([...stale, host]);
    expect(stale.every((s) => previousAddress(s, host))).toBe(true);
    expect(previousAddress(host, host)).toBe(false);
  });

  it("preserves paired loopback machines, named local servers and their order, including private mode", () => {
    const paired = computer("http://127.0.0.1:52288", "cd_fixture");
    const office = computer("http://[::1]:53100", "b".repeat(64), "Office");
    const remote = computer("https://studio.example", "cd_remote");
    const login = { ...paired, id: "login/second", login: { key: "separate", number: 2 } };
    const saved = [stale[1]!, remote, office, ...stale.slice(2), paired, login, host];
    expect(availableComputers(saved, host, false)).toEqual([host, remote, office, paired]);
    expect(availableComputers(saved, host, true)).toEqual([host, office, paired]);
    expect(previousAddress(login, host)).toBe(false);
  });

  it("does not conflate port reuse with the injected login or send its token to an old named port", () => {
    const duplicate = { ...host, token: "cd_other" };
    const former = computer("http://127.0.0.1:49560", host.token, "Old launch");
    const other = computer("https://studio.example", "cd_remote");
    expect(availableComputers([duplicate, former, other, host, host, other], host, false)).toEqual([
      host,
      other,
    ]);
    expect(
      availableComputers(
        [{ ...other, url: "invalid" }, { ...other, url: other.url + "/path" }, { ...other, token: "" }, host],
        host,
        false,
      ),
    ).toEqual([host]);
  });
});

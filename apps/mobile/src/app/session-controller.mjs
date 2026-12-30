// Paired member client. Credentials and private content live in memory.
// Screen hiding blocks reads but is not device authentication.
import { wrap, unwrap } from "./phone-lock.mjs";
export class MobileSessionController {
  #sealed = null;
  get protected() {
    return this.#sealed !== null;
  }
  async protect(phrase) {
    if (!this.isConnected || this.#sealed)
      throw Error("Open this session first.");
    const generation = this.#generation;
    const sealed = await wrap(this.#token, phrase);
    if (generation !== this.#generation) throw Error("This session changed.");
    this.#sealed = sealed;
  }
  #token = null;
  #generation = 0;
  #request = new AbortController();
  #clearPending() {
    this.#generation++;
    this.#request.abort();
    this.#request = new AbortController();
  }
  #routeTicket = null;
  #deviceId = null;

  constructor({ baseUrl, fetchImpl = fetch } = {}) {
    if (!baseUrl) {
      throw new Error(
        "MobileSessionController requires a same-origin or explicit server baseUrl.",
      );
    }
    const parsed = new URL(baseUrl);
    if (
      parsed.protocol !== "https:" &&
      !(
        parsed.protocol === "http:" &&
        (parsed.hostname === "127.0.0.1" ||
          parsed.hostname === "localhost" ||
          parsed.hostname === "[::1]")
      )
    ) {
      throw new Error("Mobile client requires https:// or loopback http://.");
    }
    if (
      parsed.username ||
      parsed.password ||
      parsed.search ||
      parsed.hash ||
      parsed.pathname !== "/" ||
      (typeof window !== "undefined" &&
        parsed.origin !== window.location.origin)
    )
      throw Error("Use the current Chausar origin.");
    this.baseUrl = parsed.origin;
    this.fetchImpl = fetchImpl.bind(globalThis);
    this.locked = false;
    this.workspaceVersions = {};
    this.workspaces = [];
    this.activeWorkspaceId = null;
    this.conversations = [];
    this.activeConversationId = null;
    this.messages = [];
  }

  get isConnected() {
    return this.#token !== null && !this.locked;
  }

  get hasSession() {
    return this.#token !== null || this.protected;
  }

  get deviceId() {
    return this.#deviceId;
  }

  /** Optional extra connection guard only — never an independent credential. */
  setRouteTicketGuard(ticket) {
    this.#routeTicket = ticket ? String(ticket) : null;
  }

  #headers(workspaceId = this.activeWorkspaceId) {
    if (!this.#token) {
      throw new Error("Pair this phone with a one-use code first.");
    }
    if (this.locked) {
      throw new Error("Unlock Chausar before accessing workspaces or chats.");
    }
    const h = {
      "content-type": "application/json",
      authorization: `Bearer ${this.#token}`,
    };
    if (workspaceId) h["x-chausar-workspace"] = workspaceId;
    if (this.#routeTicket) h["x-chausar-route-ticket"] = this.#routeTicket;
    return h;
  }

  async #callOp(op, input = {}, workspaceId = this.activeWorkspaceId) {
    const generation = this.#generation;
    const resp = await this.fetchImpl(`${this.baseUrl}/api/op/${op}`, {
      method: "POST",
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
      signal: AbortSignal.any([
        this.#request.signal,
        AbortSignal.timeout(20000),
      ]),
      headers: this.#headers(workspaceId),
      body: JSON.stringify(input),
    });
    const body = await resp.json().catch(() => ({}));
    if (generation !== this.#generation) throw Error("This session changed.");
    if (resp.status === 401) {
      this.disconnectLocal();
      throw new Error(body?.error?.message || "This device was disconnected.");
    }
    if (!resp.ok || !Object.prototype.hasOwnProperty.call(body, "ok")) {
      throw new Error(
        body?.error?.message || `Operation ${op} failed (${resp.status}).`,
      );
    }
    return body.ok;
  }

  async preview(code) {
    if (this.hasSession) throw Error("Disconnect this device first.");
    this.#clearPending();
    const generation = this.#generation;
    const res = await this.fetchImpl(this.baseUrl + "/api/pair/preview", {
      method: "POST",
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
      referrerPolicy: "no-referrer",
      headers: { "content-type": "application/json" },
      signal: AbortSignal.any([
        this.#request.signal,
        AbortSignal.timeout(20000),
      ]),
      body: JSON.stringify({ code }),
    });
    const r = (await res.json()).ok;
    if (
      generation !== this.#generation ||
      !res.ok ||
      r?.role !== "member" ||
      !/^[0-9a-f]{64}$/.test(r.revision) ||
      !Array.isArray(r.rooms) ||
      r.every !== !r.rooms.length ||
      r.rooms.some((room) => typeof room?.name !== "string")
    )
      throw Error("Check the member invitation.");
    return r;
  }

  /** Pair using a one-use member code from the owner. Never accepts or stores a raw bearer in UI storage. */
  async pairWithCode({ code, revision, deviceName = "Phone" }) {
    if (this.hasSession) throw Error("Disconnect this device first.");
    this.#clearPending();
    const platform = "mobile-member";
    const cleanCode = String(code || "").trim();
    const cleanName = String(deviceName || "Phone").trim();
    if (!cleanCode || !/^[0-9a-f]{64}$/.test(revision)) {
      throw new Error("Enter the one-use pairing code.");
    }
    const generation = this.#generation;
    const resp = await this.fetchImpl(`${this.baseUrl}/api/pair`, {
      method: "POST",
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
      signal: AbortSignal.any([
        this.#request.signal,
        AbortSignal.timeout(20000),
      ]),
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        code: cleanCode,
        revision,
        name: cleanName,
        platform,
      }),
    });
    const body = await resp.json().catch(() => ({}));
    if (generation !== this.#generation) throw Error("This session changed.");
    if (!resp.ok || !body?.ok?.token) {
      throw new Error(
        body?.error?.message || "Pairing code was rejected or expired.",
      );
    }
    if (body.ok.role !== "member" || !body.ok.device_id)
      throw Error("Use a member invitation.");
    this.#token = String(body.ok.token);
    this.#deviceId = body.ok.device_id ? String(body.ok.device_id) : null;
    this.locked = false;
    return { deviceId: this.#deviceId, role: body.ok.role || "member" };
  }

  /** Sync authorized workspaces via `workspaces.sync_collections` `{have}` -> `{versions, upsert, delete}`. */
  async syncWorkspaces() {
    const delta = await this.#callOp(
      "workspaces.sync_collections",
      { have: { ...this.workspaceVersions } },
      null,
    );
    const byId = new Map(this.workspaces.map((w) => [w.id, w]));
    for (const w of delta.upsert || []) {
      if (w && w.id) byId.set(w.id, w);
    }
    for (const removedId of delta.delete || []) {
      byId.delete(removedId);
      delete this.workspaceVersions[removedId];
    }
    for (const [id, hash] of Object.entries(delta.versions || {})) {
      this.workspaceVersions[id] = hash;
    }
    this.workspaces = Array.from(byId.values());
    if (this.activeWorkspaceId && !byId.has(this.activeWorkspaceId)) {
      this.activeWorkspaceId = null;
      this.conversations = [];
      this.activeConversationId = null;
      this.messages = [];
    }
    return this.workspaces;
  }

  back() {
    this.#clearPending();
    this.activeWorkspaceId = null;
    this.activeConversationId = null;
    this.messages = [];
    this.conversations = [];
  }
  async openWorkspace(workspaceId) {
    const found = this.workspaces.find((w) => w.id === workspaceId);
    if (!found) {
      throw new Error("That workspace is not available on this device.");
    }
    this.#clearPending();
    this.conversations = [];
    this.activeWorkspaceId = workspaceId;
    this.activeConversationId = null;
    this.messages = [];
    const list = await this.#callOp("conversations.list", {}, workspaceId);
    this.conversations = Array.isArray(list) ? list : list?.conversations || [];
    return this.conversations;
  }

  async openConversation(conversationId) {
    if (!this.activeWorkspaceId) {
      throw new Error("Choose a workspace first.");
    }
    if (!this.conversations.some((v) => v.id === conversationId))
      throw Error("Select a listed chat.");
    this.#clearPending();
    this.messages = [];
    this.activeConversationId = conversationId;
    const list = await this.#callOp(
      "messages.list",
      { conversation_id: conversationId },
      this.activeWorkspaceId,
    );
    this.messages = Array.isArray(list) ? list : list?.messages || [];
    return this.messages;
  }

  async sendMessage(text) {
    if (this.locked) throw Error("Unlock Chausar to send a message.");
    const clean = String(text || "").trim();
    if (!clean) {
      throw new Error("Write a message before sending.");
    }
    if (!this.activeWorkspaceId || !this.activeConversationId) {
      throw new Error("Open a chat first.");
    }
    const sent = await this.#callOp(
      "messages.send",
      { conversation_id: this.activeConversationId, text: clean },
      this.activeWorkspaceId,
    );
    await this.openConversation(this.activeConversationId);
    return sent;
  }

  /** Lock hides all private data and blocks API calls until explicitly unlocked. */
  lock() {
    this.back();
    this.locked = true;
    if (this.protected) this.#token = null;
    this.workspaces = [];
    this.workspaceVersions = {};
  }

  async unlock(phrase = "") {
    if (this.protected && this.locked) {
      const generation = this.#generation;
      const value = await unwrap(this.#sealed, phrase);
      if (generation !== this.#generation) throw Error("This session changed.");
      this.#token = value;
    }
    if (!this.#token) {
      throw new Error("No active session to unlock. Pair this phone again.");
    }
    this.locked = false;
  }

  /** Clear in-memory credentials and private state locally (used on navigate away / pagehide). */
  disconnectLocal() {
    this.#clearPending();
    this.#token = null;
    this.#sealed = null;
    this.#routeTicket = null;
    this.#deviceId = null;
    this.locked = false;
    this.workspaceVersions = {};
    this.workspaces = [];
    this.activeWorkspaceId = null;
    this.conversations = [];
    this.activeConversationId = null;
    this.messages = [];
  }

  /** Revoke this member device on the server via `devices.sign_out`, then wipe local credentials & state. */
  async signOutAndDisconnect() {
    if (this.protected && this.locked)
      throw Error("Unlock before signing out.");
    const token = this.#token;
    const ticket = this.#routeTicket;
    try {
      if (token) {
        const headers = {
          "content-type": "application/json",
          authorization: `Bearer ${token}`,
        };
        if (ticket) headers["x-chausar-route-ticket"] = ticket;
        const response = await this.fetchImpl(
          `${this.baseUrl}/api/op/devices.sign_out`,
          {
            method: "POST",
            credentials: "omit",
            redirect: "error",
            cache: "no-store",
            signal: AbortSignal.any([
              this.#request.signal,
              AbortSignal.timeout(20000),
            ]),
            headers,
            body: JSON.stringify({}),
          },
        );
        if (!response.ok && response.status !== 401)
          throw Error("Could not confirm sign out.");
      }
    } finally {
      this.disconnectLocal();
    }
  }
}

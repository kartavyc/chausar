import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { afterEach, expect, it, vi } from "vitest";
import { savedSigninsSession, type InvokeSignins } from "@/features/browser/saved-signins-session";

const origin = "https://contacts.test:8443";
const entry = { id: "contact", revision: "revision", origin, updated_at: 1_800_000_000_000 };
const destination = { tab: "private-tab", document: "fixture-document", origin };
const done = { ok: { ok: true } };
const list = { ok: { locked: false, entries: [entry] } };

afterEach(() => vi.useRealTimers());

it("uses the contact-only vault channel and requires a current exact site selection", async () => {
  const invoke = vi.fn<InvokeSignins>().mockResolvedValueOnce(done).mockResolvedValueOnce(list);
  const contacts = savedSigninsSession(invoke, "workspace", "profile", () => true, "contacts");
  await expect(contacts.fill(entry, destination, "email")).resolves.toBe("cancelled");
  expect(invoke).not.toHaveBeenCalled();

  await contacts.unlock();
  await expect(
    contacts.fill(entry, { ...destination, origin: "https://contacts.test" }, "email"),
  ).resolves.toBe("conflict");
  await expect(contacts.fill({ ...entry, revision: "older" }, destination, "email")).resolves.toBe(
    "conflict",
  );
  expect(invoke).toHaveBeenCalledTimes(2);
  invoke.mockResolvedValueOnce(done);
  await expect(contacts.fill(entry, destination, "email")).resolves.toBe("filled");
  expect(invoke).toHaveBeenLastCalledWith("saved_signins", {
    op: "browser.saved_signins_contacts_fill",
    workspace: "workspace",
    input: { ...destination, profile: "profile", field: "email", id: entry.id, revision: entry.revision },
  });
  contacts.dispose();
});

it("keeps contact values out of session state and discards late fill replies after lock", async () => {
  const marker = "synthetic-contact-marker";
  const invoke = vi.fn<InvokeSignins>().mockResolvedValueOnce(done).mockResolvedValueOnce(list);
  const contacts = savedSigninsSession(invoke, "workspace", "profile", () => true, "contacts");
  await contacts.unlock();
  invoke.mockResolvedValueOnce({ ok: { ...entry, revision: "new", fields: { name: marker } } });
  await contacts.change({ kind: "save", target: entry, credentials: { origin, fields: { name: marker } } });
  expect(JSON.stringify(contacts.getState())).not.toContain(marker);
  expect(invoke).toHaveBeenLastCalledWith("saved_signins", {
    op: "browser.saved_signins_contacts_update",
    workspace: "workspace",
    input: { origin, profile: "profile", id: entry.id, revision: entry.revision, fields: { name: marker } },
  });
  let finish!: (value: unknown) => void;
  invoke
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    )
    .mockResolvedValueOnce(done);
  const filling = contacts.fill({ ...entry, revision: "new" }, destination, "name");
  contacts.lock();
  finish(done);
  await expect(filling).resolves.toBe("cancelled");
  expect(contacts.getState().entries).toEqual([]);
});

const guardSource = readFileSync(
  new URL("../../../crates/browser/src/private/contact.js", import.meta.url),
  "utf8",
);

function contactFixture() {
  const browserWindow = { origin };
  const document = {
    visibilityState: "visible",
    activeElement: null as Input | null,
    elementFromPoint: () => document.activeElement,
    createElement: () => new Input(),
  };
  class Input {
    type = "email";
    value = "";
    maxLength = 512;
    autocomplete = "email";
    disabled = false;
    visible = true;
    left = 8;
    hasAttribute(_name: string) {
      return false;
    }
    form = { method: "post", target: "", action: origin + "/submit", elements: [] as Input[] };
    checkVisibility() {
      return this.visible;
    }
    getRootNode() {
      return document;
    }
    matches() {
      return this.disabled;
    }
    closest() {
      return null;
    }
    getAttribute(name: string) {
      return name === "autocomplete" ? this.autocomplete : null;
    }
    getBoundingClientRect() {
      return { left: this.left, top: 8, width: 20, height: 20 };
    }
  }
  const node = new Input();
  node.form.elements.push(node);
  document.activeElement = node;
  const world = {
    window: browserWindow,
    top: browserWindow,
    isSecureContext: true,
    location: { origin },
    innerWidth: 100,
    innerHeight: 100,
    document,
    HTMLInputElement: Input,
    URL,
  };
  const contactField = runInNewContext(`(${guardSource})`, world) as {
    (site: string, field: string): Input | null;
    call(node: Input, site: string, field: string, value: string, expires: number): boolean;
  };
  return { world, document, node, Input, contactField };
}

it("accepts only an empty, visible, focused contact input on the exact HTTPS site", () => {
  const permitted = contactFixture();
  expect(permitted.contactField(origin, "email")).toBe(permitted.node);

  for (const alter of [
    ({ world }: ReturnType<typeof contactFixture>) => {
      world.isSecureContext = false;
    },
    ({ world }: ReturnType<typeof contactFixture>) => {
      world.top = { origin };
    },
    ({ world }: ReturnType<typeof contactFixture>) => {
      world.window.origin = "https://contacts.test";
    },
    ({ document }: ReturnType<typeof contactFixture>) => {
      document.activeElement = null;
    },
    ({ document }: ReturnType<typeof contactFixture>) => {
      document.visibilityState = "hidden";
    },
    ({ document }: ReturnType<typeof contactFixture>) => {
      document.elementFromPoint = () => null;
    },
    ({ node }: ReturnType<typeof contactFixture>) => {
      node.value = "fixture-filled";
    },
    ({ node }: ReturnType<typeof contactFixture>) => {
      node.visible = false;
    },
    ({ node }: ReturnType<typeof contactFixture>) => {
      node.disabled = true;
    },
    ({ node }: ReturnType<typeof contactFixture>) => {
      node.left = 110;
    },
    ({ node }: ReturnType<typeof contactFixture>) => {
      node.autocomplete = "cc-number";
    },
    ({ node }: ReturnType<typeof contactFixture>) => {
      node.form.action = "https://different.test";
    },
    ({ node, Input }: ReturnType<typeof contactFixture>) => {
      const incompatible = new Input();
      incompatible.type = "password";
      node.form.elements.push(incompatible);
    },
  ]) {
    const fixture = contactFixture();
    alter(fixture);
    expect(fixture.contactField(origin, "email")).toBeNull();
  }
  expect(permitted.contactField(origin, "name")).toBeNull();
  expect(permitted.contactField("https://contacts.test", "email")).toBeNull();
});

it("writes only the still-focused reviewed node, within the fill deadline", () => {
  const { contactField, document, node, Input } = contactFixture();
  const value = "fixture@example.test";
  const deadline = Date.now() + 1000;
  const other = new Input();
  other.form = node.form;
  node.form.elements.push(other);

  expect(contactField.call(node, origin, "email", value, Date.now() - 1)).toBe(false);
  node.maxLength = 5;
  expect(contactField.call(node, origin, "email", value, deadline)).toBe(false);
  node.maxLength = 512;
  document.activeElement = other;
  expect(contactField.call(node, origin, "email", value, deadline)).toBe(false);
  document.activeElement = node;
  expect(node.value).toBe("");
  expect(contactField.call(node, origin, "email", value, deadline)).toBe(true);
  expect(node.value).toBe(value);
  expect(other.value).toBe("");
});

it("sends only a current selection to the foreground sign-in operation", async () => {
  const invoke = vi.fn<InvokeSignins>().mockResolvedValueOnce(done).mockResolvedValueOnce(list);
  const signins = savedSigninsSession(invoke, "workspace", "profile", () => true);
  await signins.unlock();
  await expect(signins.fill(entry, destination, "one-time-code")).resolves.toBe("cancelled");
  await expect(
    signins.fill(entry, { ...destination, origin: "https://contacts.test" }, "username"),
  ).resolves.toBe("conflict");
  expect(invoke).toHaveBeenCalledTimes(2);
  invoke.mockResolvedValueOnce(done);
  await expect(signins.fill(entry, destination, "current-password")).resolves.toBe("filled");
  expect(invoke).toHaveBeenLastCalledWith("saved_signins", {
    op: "browser.saved_signins_fill",
    workspace: "workspace",
    input: {
      ...destination,
      profile: "profile",
      field: "current-password",
      id: entry.id,
      revision: entry.revision,
    },
  });
  signins.dispose();
});

it("requires the same visible current-password box in a single-site sign-in form", () => {
  const { node, Input, contactField } = contactFixture();
  const field = "current-password";
  const dispatch = () => contactField.call(node, origin, field, "fixture", Date.now() + 1000);
  node.type = "password";
  node.autocomplete = field;
  expect(contactField(origin, field)).toBe(node);
  node.form.method = "get";
  expect(dispatch()).toBe(false);
  node.form.method = "post";
  node.form.target = "_blank";
  expect(dispatch()).toBe(false);
  node.form.target = "";
  const extra = new Input();
  extra.autocomplete = "one-time-code";
  node.form.elements.push(extra);
  expect(dispatch()).toBe(false);
  extra.autocomplete = "username";
  extra.hasAttribute = (name) => name === "formaction";
  expect(dispatch()).toBe(false);
  extra.hasAttribute = () => false;
  node.type = "text";
  expect(dispatch()).toBe(false);
  node.type = "password";
  expect(node.value).toBe("");
  expect(dispatch()).toBe(true);
  expect(node.value).toBe("fixture");
  expect(extra.value).toBe("");
});

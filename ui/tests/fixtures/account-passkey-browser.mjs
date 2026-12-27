import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { chromium, expect } from "@playwright/test";

// Invoked only by the ignored account server test, which seeds a fictional email sign-in.
const { origin, owner, email } = JSON.parse(readFileSync(0, "utf8"));
assert.match(origin, /^http:\/\/127\.0\.0\.1:\d+$/);

async function call(op, input = {}) {
  const response = await fetch(`${origin}/api/op/${op}`, {
    method: "POST",
    headers: { authorization: `Bearer ${owner}`, "content-type": "application/json" },
    body: JSON.stringify(input),
    redirect: "error",
    signal: AbortSignal.timeout(5_000),
  });
  const result = await response.json();
  assert.equal(response.ok, true, `${op} failed (${response.status}, ${result.error?.code})`);
  return result.ok;
}

const label = "Chromium test passkey";
const finished = "Return to Chausar. You can close this tab.";
const failed = "The passkey request did not finish. Return to Chausar or try again.";

async function run() {
  const browser = await chromium.launch({
    headless: true,
    timeout: 15_000,
    args: ["--no-proxy-server", "--host-resolver-rules=MAP localhost 127.0.0.1, MAP * ~NOTFOUND"],
  });
  try {
    const context = await browser.newContext({ locale: "en-IN", serviceWorkers: "block" });
    const allowed = new Set();
    await context.route("**/*", (route) =>
      allowed.has(route.request().url()) ? route.continue() : route.abort(),
    );
    const page = await context.newPage();
    page.setDefaultTimeout(8_000);
    const cdp = await context.newCDPSession(page);
    await cdp.send("WebAuthn.enable");
    const { authenticatorId } = await cdp.send("WebAuthn.addVirtualAuthenticator", {
      options: {
        protocol: "ctap2",
        transport: "internal",
        hasResidentKey: true,
        hasUserVerification: true,
        isUserVerified: true,
        automaticPresenceSimulation: true,
      },
    });

    async function open(input, buttonName) {
      const { authorization, attempt } = await call("account.passkey_begin", input);
      assert.ok(
        /^http:\/\/localhost:\d+\/passkey\/[a-f0-9]{32}\/$/.test(authorization),
        "expected the server's loopback passkey page",
      );
      allowed.clear();
      for (const suffix of ["", "ceremony.js", "options", "response"]) allowed.add(authorization + suffix);
      const navigation = await page.goto(authorization);
      assert.equal(navigation?.status(), 200);
      await expect(page.getByRole("heading", { name: "Chausar passkey" })).toBeVisible();
      const button = page.getByRole("button", { name: buttonName, exact: true });
      await expect(button).toBeEnabled();
      return { selection: { attempt }, button, responseUrl: `${authorization}response` };
    }

    async function submit({ button, responseUrl }, httpStatus, message) {
      const [response] = await Promise.all([
        page.waitForResponse(
          (response) => response.url() === responseUrl && response.request().method() === "POST",
        ),
        button.click(),
      ]);
      assert.equal(response.status(), httpStatus);
      await expect(page.getByRole("status")).toHaveText(message);
    }

    const setup = await call("account.passkey_status");
    assert.equal(setup.email_proof, true);
    const enrollment = await open(
      { mode: "enroll", account_id: setup.account_id, session: setup.session, label },
      "Create a new passkey",
    );
    await submit(enrollment, 200, finished);
    assert.equal((await call("account.passkey_status")).keys.length, 0);
    assert.deepEqual(await call("account.passkey_finish", enrollment.selection), {
      state: "complete",
      mode: "enroll",
    });
    assert.deepEqual(
      (await call("account.passkey_status")).keys.map((key) => key.label),
      [label],
    );
    await call("account.sign_out");

    const signIn = { mode: "sign_in", email };
    const denied = await open(signIn, "Continue");
    await cdp.send("WebAuthn.setResponseOverrideBits", { authenticatorId, isBogusSignature: true });
    await submit(denied, 400, failed);
    assert.deepEqual(await call("account.passkey_finish", denied.selection), { state: "rejected" });
    assert.equal((await call("account.status")).session, null);
    await cdp.send("WebAuthn.setResponseOverrideBits", { authenticatorId });

    const cancelled = await open(signIn, "Continue");
    await cdp.send("WebAuthn.setAutomaticPresenceSimulation", { authenticatorId, enabled: false });
    await cancelled.button.click();
    await expect(cancelled.button).toBeDisabled();
    assert.deepEqual(await call("account.passkey_finish", cancelled.selection), { state: "waiting" });
    assert.deepEqual(await call("account.passkey_cancel", cancelled.selection), { state: "cancelled" });
    assert.deepEqual(await call("account.passkey_finish", cancelled.selection), { state: "expired" });
    assert.equal((await call("account.status")).session, null);

    // Leaving the cancelled page ends its pending browser prompt before the next request.
    await page.goto("about:blank");
    await cdp.send("WebAuthn.setAutomaticPresenceSimulation", { authenticatorId, enabled: true });
    const login = await open(signIn, "Continue");
    await submit(login, 200, finished);
    assert.equal((await call("account.status")).session, null);
    assert.deepEqual(await call("account.passkey_finish", login.selection), {
      state: "complete",
      mode: "sign_in",
    });
    const { session } = await call("account.status");
    assert.equal(session?.email, email);
    assert.equal(session.account_id, setup.account_id);
  } finally {
    await browser.close();
  }
}

try {
  await run();
} catch (error) {
  console.error(String(error?.stack ?? error).replace(/\/passkey\/[a-f0-9]{32}\//g, "/passkey/[redacted]/"));
  process.exitCode = 1;
}

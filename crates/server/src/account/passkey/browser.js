"use strict";

const hi = navigator.language.toLowerCase().startsWith("hi");
const words = hi
  ? {
      title: "Chausar पासकी",
      start: "पासकी का इस्तेमाल करें, फिर Chausar पर लौटें।",
      continue: "जारी रखें",
      register: "नई पासकी बनाएँ",
      done: "Chausar पर लौटें। आप यह टैब बंद कर सकते हैं।",
      unavailable: "इस ब्राउज़र में पासकी उपलब्ध नहीं हैं। Chausar पर लौटें।",
      failed: "पासकी का अनुरोध पूरा नहीं हुआ। Chausar पर लौटें या फिर कोशिश करें।",
    }
  : {
      title: "Chausar passkey",
      start: "Continue with a passkey, then return to Chausar.",
      continue: "Continue",
      register: "Create a new passkey",
      done: "Return to Chausar. You can close this tab.",
      unavailable: "Passkeys are unavailable in this browser. Return to Chausar.",
      failed: "The passkey request did not finish. Return to Chausar or try again.",
    };
document.documentElement.lang = hi ? "hi" : "en";
document.title = words.title;
document.querySelector("h1").textContent = words.title;
const button = document.getElementById("continue");
const status = document.getElementById("status");
button.textContent = words.continue;
status.textContent = words.start;

const decode = (value) =>
  Uint8Array.from(atob(value.replace(/-/g, "+").replace(/_/g, "/")), (character) =>
    character.charCodeAt(0),
  );
function encode(buffer) {
  let binary = "";
  for (const byte of new Uint8Array(buffer)) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

function browserOptions({ create, public_key: options }) {
  const parse = create
    ? PublicKeyCredential.parseCreationOptionsFromJSON
    : PublicKeyCredential.parseRequestOptionsFromJSON;
  if (parse) return parse.call(PublicKeyCredential, options);
  options.challenge = decode(options.challenge);
  if (create) options.user.id = decode(options.user.id);
  for (const descriptor of options[create ? "excludeCredentials" : "allowCredentials"] ?? []) {
    descriptor.id = decode(descriptor.id);
  }
  return options;
}

function browserReply(credential, create) {
  if (typeof credential.toJSON === "function") return credential.toJSON();
  const response = credential.response;
  const encoded = { clientDataJSON: encode(response.clientDataJSON) };
  if (create) {
    encoded.attestationObject = encode(response.attestationObject);
    if (response.getTransports) encoded.transports = response.getTransports();
  } else {
    encoded.authenticatorData = encode(response.authenticatorData);
    encoded.signature = encode(response.signature);
    if (response.userHandle) encoded.userHandle = encode(response.userHandle);
  }
  return {
    id: credential.id,
    rawId: encode(credential.rawId),
    type: credential.type,
    response: encoded,
    clientExtensionResults: credential.getClientExtensionResults(),
  };
}

async function post(path, body) {
  const response = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    credentials: "omit",
    cache: "no-store",
    redirect: "error",
    mode: "same-origin",
    // Keep the POST Origin even though the page itself suppresses referrers.
    // Refer only to the origin so the request never repeats the ceremony path.
    referrer: window.location.origin,
    referrerPolicy: "same-origin",
  });
  if (!response.ok) throw new Error();
  return response.json();
}

if (!window.isSecureContext || !window.PublicKeyCredential || !navigator.credentials) {
  status.textContent = words.unavailable;
} else {
  const path = window.location.pathname;
  let stage;
  async function show() {
    stage = await post(`${path}options`, {});
    button.textContent = stage.create ? words.register : words.continue;
    button.disabled = false;
  }
  button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      const options = { publicKey: browserOptions(stage) };
      const credential = await (stage.create
        ? navigator.credentials.create(options)
        : navigator.credentials.get(options));
      if (!credential) throw new Error();
      const reply = await post(`${path}response`, {
        request: stage.request,
        credential: browserReply(credential, stage.create),
      });
      if (reply.more) await show();
      else {
        button.hidden = true;
        status.textContent = words.done;
      }
    } catch {
      status.textContent = words.failed;
      await show().catch(() => {});
    }
  });
  void show().catch(() => {
    status.textContent = words.failed;
  });
}

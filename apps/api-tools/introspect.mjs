// Load a GraphQL schema from the one address the owner entered, only after they
// confirm it. The request goes through the bridge, so the same address, redirect,
// time and credential rules apply. The reply is a description to review. It selects
// nothing, and the installed server never repeats this request.
import { assertValidSchema, getIntrospectionQuery } from "graphql";
import { compile, perform } from "./bridge.mjs";
import { graphSchema } from "./imports.mjs";

// The same limit as a schema file.
const LIMIT = 8_000_000;

async function request(endpoint, options) {
  const name = "IntrospectionQuery";
  const queries = [{ name, query: getIntrospectionQuery(options) }];
  const tool = compile({ name: "schema", endpoint, queries }).get(name);
  const { content } = await perform(tool, {}, () => {}, LIMIT);
  return content[0].text;
}

export async function loadSchema(endpoint) {
  let source = await request(endpoint);
  // Older services reject a question about exclusive inputs, so ask only when the
  // schema says it can answer. Without it such an input would look like an ordinary one.
  const meta = JSON.parse(source).data?.__schema?.types?.find((type) => type?.name === "__Type");
  if (meta?.fields?.some((field) => field?.name === "isOneOf"))
    source = await request(endpoint, { oneOf: true });
  assertValidSchema(graphSchema(source));
  return source;
}

// Never repeat the service's own words or a key here.
function explain(error, t) {
  if (error?.kind === "key")
    return t(
      "Check CHAUSAR_SERVICE_TOKEN and CHAUSAR_SERVICE_HEADER. A key is sent only over HTTPS, as a bearer token or in a custom X- header.",
      "CHAUSAR_SERVICE_TOKEN और CHAUSAR_SERVICE_HEADER जाँचें। कुंजी केवल HTTPS पर, बेयरर टोकन या अलग X- हेडर में भेजी जाती है।",
    );
  if (error?.kind === "refused")
    return t(
      "The service refused access to its schema. Check the key as described in the README, or use a schema file with 3 or 5.",
      "सेवा ने स्कीमा देने से मना किया। README के अनुसार कुंजी जाँचें या 3 या 5 के साथ स्कीमा फ़ाइल चुनें।",
    );
  if (error?.kind === "size")
    return t(
      "The schema is over 8 MB. Save the queries you need in a file and use 2.",
      "स्कीमा 8 MB से बड़ी है। ज़रूरी क्वेरी फ़ाइल में सहेजें और 2 चुनें।",
    );
  if (error?.kind === "echo")
    return t(
      "The service sent your key back in its reply, so the schema was not used. Check the service before you share a key with it.",
      "सेवा ने जवाब में आपकी कुंजी लौटाई, इसलिए स्कीमा इस्तेमाल नहीं हुई। कुंजी देने से पहले सेवा जाँचें।",
    );
  if (error?.name === "TimeoutError")
    return t(
      "The service took too long to reply. Try again later, or use a schema file with 3 or 5.",
      "सेवा ने जवाब देने में ज़्यादा समय लिया। बाद में कोशिश करें या 3 या 5 के साथ स्कीमा फ़ाइल चुनें।",
    );
  return t(
    "The service did not return a complete schema. It may be offline, redirect or block schema requests. Check the address, or use a schema file with 3 or 5.",
    "सेवा से पूरी स्कीमा नहीं मिली। हो सकता है वह बंद हो, दूसरे पते पर भेजती हो या स्कीमा के अनुरोध रोकती हो। पता जाँचें या 3 या 5 के साथ स्कीमा फ़ाइल चुनें।",
  );
}

export async function confirmSchema(endpoint, ask, t) {
  console.log(
    t(
      `Setup will ask ${endpoint} to describe its schema, in one or two requests. It will not run any of the service's operations.`,
      `सेटअप ${endpoint} से एक या दो अनुरोधों में उसकी स्कीमा का विवरण माँगेगा। वह सेवा की कोई कार्रवाई नहीं चलाएगा।`,
    ),
  );
  console.log(
    process.env.CHAUSAR_SERVICE_TOKEN
      ? t(
          "The key in CHAUSAR_SERVICE_TOKEN will be sent to this address. It will not be saved.",
          "CHAUSAR_SERVICE_TOKEN की कुंजी इस पते पर भेजी जाएगी। वह सहेजी नहीं जाएगी।",
        )
      : t("No key will be sent.", "कोई कुंजी नहीं भेजी जाएगी।"),
  );
  const answer = await ask(
    t(
      "Type LOAD to contact the service. Return cancels.",
      "सेवा से संपर्क करने के लिए LOAD लिखें। रद्द करने के लिए एंटर दबाएँ।",
    ),
  );
  if (answer !== "LOAD") throw Error(t("Cancelled", "रद्द किया गया"));
  try {
    return await loadSchema(endpoint);
  } catch (error) {
    throw Error(explain(error, t));
  }
}

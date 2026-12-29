import type { Words } from "../../said-match";

/** What the net crate says to the owner, in Hindi. */
export const hi: Words = {
  "This address looks like a payment or an order.": "यह पता किसी भुगतान या ऑर्डर का लगता है।",
  "Open the public details page. Review any payment separately in the browser.":
    "सार्वजनिक जानकारी वाला पेज खोलें। भुगतान की जाँच ब्राउज़र में अलग से करें।",
  "Check the destination and open its public address directly.": "पता जाँचें और उसका सार्वजनिक लिंक सीधे खोलें।",
  "This page redirected to a different site or an address that could send data.":
    "यह पेज किसी दूसरी साइट या ऐसे पते पर ले जा रहा था जिससे जानकारी भेजी जा सकती है।",
  "This web address contains sign-in or payment details.": "इस वेब पते में साइन इन या भुगतान की जानकारी है।",
  "Use a public link without credentials. Sign in privately in the browser if needed.":
    "ऐसा सार्वजनिक लिंक इस्तेमाल करें जिसमें साइन इन की जानकारी न हो। ज़रूरत हो तो ब्राउज़र में निजी तौर पर साइन इन करें।",
  "The page redirected to a different web origin.": "पेज ने दूसरे वेब पते पर भेजा।",
  "A saved key is never sent to {host} over plain http, where anyone on the way could read it.":
    "सहेजी गई कुंजी {host} को सादे http पर कभी नहीं भेजी जाती, जहाँ रास्ते में कोई भी उसे पढ़ सकता है।",
  "A saved key is only sent to an https:// address.": "सहेजी गई कुंजी केवल https:// पते पर भेजी जाती है।",
  "A web address cannot carry a name and password.": "वेब पते में नाम और पासवर्ड नहीं रखे जा सकते।",
  "Check the address, or try again later.": "पता जाँचें, या बाद में फिर कोशिश करें।",
  "Check the address.": "पता जाँचें।",
  "It should start with https://.": "यह https:// से शुरू होना चाहिए।",
  "That address has no host.": "उस पते में कोई होस्ट नहीं है।",
  "Use its https:// address. Plain http is only for this computer itself.":
    "इसका https:// पता इस्तेमाल करें। सादा http केवल इसी कंप्यूटर के लिए है।",
  "The answer from {host} is larger than {value} MB.": "{host} का जवाब {value} MB से बड़ा है।",
  "Use a public address. The owner can allow a host on their own network in settings.":
    "सार्वजनिक पता इस्तेमाल करें। मालिक सेटिंग में अपने नेटवर्क का होस्ट अनुमत कर सकते हैं।",
  "many new addresses on this site today": "आज इस साइट पर बहुत से नए पते",
  "{host} could not be found.": "{host} मिला नहीं।",
  "{host} is on this computer or a private network, which Chausar does not open for this.":
    "{host} इसी कंप्यूटर या निजी नेटवर्क पर है, जिसे Chausar इसके लिए नहीं खोलता।",
  "{host} sent us to an unencrypted address, so the request was not repeated there.":
    "{host} ने हमें बिना एन्क्रिप्शन वाले पते पर भेजा, इसलिए अनुरोध वहाँ दोबारा नहीं किया गया।",
  "{host} stopped answering.": "{host} ने जवाब देना बंद कर दिया।",
  "{host} keeps sending us somewhere else.": "{host} हमें बार-बार कहीं और भेज रहा है।",
};

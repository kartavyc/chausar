import type { Words } from "../../said-match";

/** What the cli crate says to the owner, in Hindi. */
export const hi: Words = {
  "A saved password could not be unlocked.": "सहेजा हुआ पासवर्ड खोला नहीं जा सका।",
  'CHAUSAR_KEY is "{v}".': 'CHAUSAR_KEY "{v}" है।',
  "Chausar could not reach this computer's secure storage.": "Chausar इस कंप्यूटर के सुरक्षित भंडार तक नहीं पहुँच सका।",
  "Enter it again in Settings. If many are affected, check that this is the same computer and key the data was saved with.":
    "इसे सेटिंग में फिर डालें। अगर बहुत से प्रभावित हैं, तो जाँचें कि यह वही कंप्यूटर और वही कुंजी है जिससे डेटा सहेजा गया था।",
  "Restore the key from a backup, or remove it and enter your passwords again.":
    "कुंजी को बैकअप से वापस लाएँ, या उसे हटाकर अपने पासवर्ड फिर डालें।",
  'Run: chmod 600 "{path}"': 'चलाएँ: chmod 600 "{path}"',
  "Set CHAUSAR_KEY to keychain or file, or leave it unset.":
    "CHAUSAR_KEY को keychain या file पर सेट करें, या उसे सेट न रखें।",
  "The key file can be read by other people on this computer.": "कुंजी की फ़ाइल इस कंप्यूटर के दूसरे लोग पढ़ सकते हैं।",
  "The key that protects your saved passwords is damaged.":
    "आपके सहेजे पासवर्ड की रक्षा करने वाली कुंजी खराब हो गई है।",
  "The key that protects your saved passwords is not the one this data was locked with.":
    "आपके सहेजे पासवर्ड की रक्षा करने वाली कुंजी वह नहीं है जिससे यह डेटा बंद किया गया था।",
  "This data was locked with the key in the {value}. Start Chausar with CHAUSAR_KEY={value2} or restore the original key.":
    "यह डेटा {value} की कुंजी से बंद किया गया था। Chausar को CHAUSAR_KEY={value2} के साथ शुरू करें, या मूल कुंजी वापस लाएँ।",
  "This data was locked with a key kept in the keychain of the computer it came from, and this computer's keychain does not have it.":
    "यह डेटा उस कंप्यूटर के keychain में रखी कुंजी से बंद किया गया था जहाँ से यह आया है, और इस कंप्यूटर के keychain में वह कुंजी नहीं है।",
  "Only one of the two computers may work with this data. If the other one still runs Chausar, stop it there first. To start without the key, move key.json out of the Chausar folder: Chausar then makes a new key, keeps everything else, and asks for your saved passwords again.":
    "दोनों कंप्यूटरों में से केवल एक ही इस डेटा के साथ काम कर सकता है। अगर दूसरे पर Chausar अब भी चल रहा है, तो पहले उसे वहाँ बंद करें। कुंजी के बिना शुरू करने के लिए key.json को Chausar फ़ोल्डर से बाहर ले जाएँ: तब Chausar नई कुंजी बनाता है, बाकी सब रखता है, और आपके सहेजे पासवर्ड फिर से माँगता है।",
  "Unlock your keychain and try again. On a server, start Chausar with CHAUSAR_KEY=file.":
    "अपना keychain खोलें और फिर कोशिश करें। सर्वर पर Chausar को CHAUSAR_KEY=file के साथ शुरू करें।",
  "A backup is already being brought back.": "एक बैकअप पहले से वापस लाया जा रहा है।",
  "A workspace is moving between computers right now.": "एक वर्कस्पेस अभी कंप्यूटरों के बीच जा रहा है।",
  "Ask the owner if you need it.": "ज़रूरत हो तो मालिक से पूछें।",
  "Back up now": "अभी बैकअप लें",
  Backups: "बैकअप",
  "Bring back a backup": "बैकअप वापस लाएँ",
  "Check a backup": "बैकअप जाँचें",
  "Choose another backup.": "कोई दूसरा बैकअप चुनें।",
  "Only the owner can bring back a backup.": "बैकअप सिर्फ़ मालिक वापस ला सकते हैं।",
  "The backup could not be made or read.": "बैकअप न बन सका, न पढ़ा जा सका।",
  "The last backup brought back": "आख़िरी बार वापस लाया गया बैकअप",
  "There is no such backup.": "ऐसा कोई बैकअप नहीं है।",
  "There is not enough free space on the disk for a backup.": "बैकअप के लिए डिस्क पर काफ़ी खाली जगह नहीं है।",
  "Free some space on the disk, then try again. Nothing of this backup was kept.":
    "डिस्क पर कुछ जगह खाली करें, फिर दोबारा कोशिश करें। इस बैकअप का कुछ भी नहीं रखा गया।",
  "This backup cannot be used: it is damaged or changed.":
    "यह बैकअप इस्तेमाल नहीं हो सकता: यह ख़राब है या बदला गया है।",
  "This backup was made while a workspace was moving to another computer, so it cannot come back.":
    "यह बैकअप तब बना था जब एक वर्कस्पेस दूसरे कंप्यूटर पर जा रहा था, इसलिए यह वापस नहीं आ सकता।",
  "Choose an older or a newer backup.": "इससे पुराना या नया बैकअप चुनें।",
  "A workspace came here from another computer after this backup, so bringing it back would lose it.":
    "इस बैकअप के बाद एक वर्कस्पेस दूसरे कंप्यूटर से यहाँ आया है, इसलिए इसे वापस लाने पर वह खो जाएगा।",
  "Take a newer backup, or move that workspace away first.": "नया बैकअप लें, या पहले उस वर्कस्पेस को कहीं और ले जाएँ।",
  "Wait for it to finish, or take the work back first.": "इसके पूरा होने तक रुकें, या पहले काम वापस ले लें।",
  "What changed since a backup": "बैकअप के बाद क्या बदला",
  "It was stopped part way, so nothing was changed.": "यह बीच में रुक गया, इसलिए कुछ नहीं बदला।",
};

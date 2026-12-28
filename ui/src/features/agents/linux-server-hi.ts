export const linuxServerHi = {
  "Add a computer": "कंप्यूटर जोड़ें",
  "Set up a Linux server": "Linux सर्वर सेट अप करें",
  "Run these commands yourself to set up a Chausar server you own.":
    "अपने चौसर सर्वर को सेट अप करने के लिए ये कमांड खुद चलाएँ।",
  "Use a Linux server you administer with systemd, curl and an x86_64 or arm64 processor. Your SSH login and sudo must work without prompts for deploy.":
    "अपने प्रबंधन वाले Linux सर्वर का इस्तेमाल करें, जिसमें systemd, curl और x86_64 या arm64 प्रोसेसर हो। डिप्लॉय के लिए SSH लॉगिन और sudo को बिना कुछ पूछे काम करना चाहिए।",
  "On this computer, have the Chausar CLI with deploy, OpenSSH (ssh and scp), and curl. Run deploy from the Chausar source folder with {playbooks}, built app pages in {ui}, and the matching binary at {binary} (x86_64 or aarch64). Use --ui or --binary if your build uses other paths.":
    "इस कंप्यूटर पर deploy वाली चौसर CLI, OpenSSH (ssh और scp) और curl चाहिए। चौसर के सोर्स फ़ोल्डर से डिप्लॉय चलाएँ, जहाँ {playbooks}, {ui} में बिल्ड किए हुए ऐप पेज और {binary} पर सर्वर के प्रोसेसर (x86_64 या aarch64) के लिए बनी बाइनरी मौजूद हों। अगर आपके बिल्ड की जगह अलग है, तो --ui या --binary इस्तेमाल करें।",
  "Install from your terminal": "अपने टर्मिनल से इंस्टॉल करें",
  "Replace {target} with your verified SSH login in each command. For a custom SSH port, use --port with Chausar deploy and -p with ssh.":
    "हर कमांड में {target} की जगह अपना सत्यापित SSH लॉगिन लिखें। अलग SSH पोर्ट के लिए Chausar deploy के साथ --port और ssh के साथ -p इस्तेमाल करें।",
  "First preview the planned SSH and SCP commands locally.":
    "पहले इसी कंप्यूटर पर देखें कि कौन-सी SSH और SCP कमांड चलेंगी।",
  "Preview install": "इंस्टॉल के चरण देखें",
  "Run the install for a new server. It starts the service on the Linux server’s loopback address and prints a one-time owner code after its checks. If you already deployed Chausar with these defaults, make a fresh code below.":
    "नए सर्वर पर इंस्टॉल करें। यह Linux सर्वर के लूपबैक पते पर सेवा शुरू करता है और जाँच के बाद मालिक के लिए एक बार इस्तेमाल होने वाला कोड दिखाता है। अगर चौसर इन्हीं सेटिंग्स के साथ पहले से डिप्लॉय है, तो नीचे दिए तरीके से नया कोड बनाएँ।",
  "Open and check the SSH tunnel": "SSH टनल खोलें और जाँचें",
  "Run this in a separate terminal on this computer and keep it open while using the server. Use a different local port for each server. If 4690 is taken or belongs to another saved login, use a free local port in the tunnel, health check and invitation link. Keep the server port at 4680 for the default install.":
    "इसे इसी कंप्यूटर पर अलग टर्मिनल में चलाएँ और सर्वर इस्तेमाल करते समय टर्मिनल खुला रखें। हर सर्वर के लिए अलग स्थानीय पोर्ट रखें। अगर 4690 व्यस्त है या किसी दूसरे सहेजे हुए लॉगिन का है, तो टनल, सेवा की जाँच और निमंत्रण लिंक तीनों में एक ही खाली स्थानीय पोर्ट इस्तेमाल करें। सामान्य इंस्टॉल में सर्वर का पोर्ट 4680 रखें।",
  "Open SSH tunnel": "SSH टनल खोलें",
  "From another terminal on this computer, check for a response with {ok} and the Chausar version.":
    "इसी कंप्यूटर पर एक और टर्मिनल से जाँचें कि जवाब में {ok} और चौसर का वर्शन दिखता है।",
  "Check health through the tunnel": "टनल से सेवा की जाँच करें",
  "If the health check fails": "अगर सेवा की जाँच विफल हो",
  "Check that the tunnel stayed open and forwards to the intended server. On the Linux server, check the service status and logs before retrying the tunnel health check.":
    "जाँचें कि टनल खुली है और सही सर्वर तक जाती है। फिर से टनल से जाँच करने से पहले Linux सर्वर पर सेवा की स्थिति और लॉग देखें।",
  "Check service status": "सेवा की स्थिति देखें",
  "Read service logs": "सेवा के लॉग देखें",
  "Join with your owner invitation": "मालिक के निमंत्रण से जुड़ें",
  "After the health check passes, add the code from deploy to the end of this link prefix. Use your tunnel’s local port. Paste the full link in Join by invitation, then review the owner access and confirm there.":
    "सेवा की जाँच सफल होने पर डिप्लॉय से मिले कोड को इस लिंक के अंत में जोड़ें। अपनी टनल का स्थानीय पोर्ट इस्तेमाल करें। पूरा लिंक ‘निमंत्रण से जुड़ें’ में चिपकाएँ, फिर मालिक की पहुँच की समीक्षा करके वहीं पुष्टि करें।",
  "The code works once within 10 minutes and grants full administrative access to all workspaces on that server. Keep it private. Use Phones and computers on the server to invite others with their own access.":
    "कोड 10 मिनट के भीतर एक बार काम करता है और उस सर्वर के सभी कार्यस्थानों के पूरे प्रबंधन अधिकार देता है। इसे निजी रखें। दूसरों को उनकी अपनी पहुँच के साथ बुलाने के लिए सर्वर पर ‘फ़ोन और कंप्यूटर’ खोलें।",
  "Get a new code or check the name": "नया कोड लें या नाम जाँचें",
  "If the code expired or was used, run this in a terminal on the Linux server. Use the new code with your tunnel address. If this desktop already has a login for this server, open the existing login.":
    "अगर कोड की अवधि खत्म हो गई या वह इस्तेमाल हो चुका है, तो इसे Linux सर्वर के टर्मिनल में चलाएँ। नया कोड अपनी टनल के पते के साथ इस्तेमाल करें। अगर इस डेस्कटॉप में इस सर्वर का लॉगिन पहले से है, तो वही लॉगिन खोलें।",
  "Make a new owner code": "मालिक के लिए नया कोड बनाएँ",
  "The computer picker shows the tunnel address. Owner computer is this desktop’s device name on the server. Rename it under Settings, Phones and computers on the server.":
    "कंप्यूटर की सूची में टनल का पता दिखता है। सर्वर पर इस डेस्कटॉप के डिवाइस का नाम Owner computer है। नाम बदलने के लिए सर्वर पर सेटिंग्स में ‘फ़ोन और कंप्यूटर’ खोलें।",
  "Select the command and copy it manually.": "कमांड चुनकर खुद कॉपी करें।",
};

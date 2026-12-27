//! The words a site uses around the records (labels, buttons, room names), in each language, and
//! how facts are written: rupees in lakh and crore only when exact, areas with their conversion.
//! These are fixed by code, so a model never writes a label, a number or a unit.

use super::model::{Amenity, Ask, Kind, Lang, Room, Status};
use chausar_kernel::Money;

/// A fixed label in the site's language.
pub fn w(lang: Lang, key: &str) -> &'static str {
    let (en, hi) = match key {
        "skip" => ("Skip to content", "सीधे सामग्री पर जाएँ"),
        "home" => ("Home", "होम"),
        "listings" => ("Homes and offices", "घर और दफ़्तर"),
        "all_listings" => ("See all listings", "सभी संपत्तियाँ देखें"),
        "featured" => ("Selected listings", "चुनी हुई संपत्तियाँ"),
        "about" => ("About us", "हमारे बारे में"),
        "claims" => ("What clients say", "ग्राहक क्या कहते हैं"),
        "contact" => ("Contact", "संपर्क"),
        "enquire" => ("Send an enquiry", "पूछताछ भेजें"),
        "send" => ("Send enquiry", "पूछताछ भेजें"),
        "call" => ("Call", "कॉल करें"),
        "whatsapp" => ("WhatsApp", "WhatsApp"),
        "email" => ("Email", "ईमेल"),
        "office" => ("Office", "दफ़्तर"),
        "price" => ("Price", "कीमत"),
        "price_on_request" => ("Price on request", "कीमत पूछने पर"),
        "carpet" => ("Carpet area", "कारपेट एरिया"),
        "configuration" => ("Configuration", "कॉन्फ़िगरेशन"),
        "status" => ("Status", "स्थिति"),
        "possession" => ("Possession", "कब्ज़ा"),
        "location" => ("Location", "जगह"),
        "project" => ("Project", "प्रोजेक्ट"),
        "registration" => ("RERA registration", "RERA पंजीकरण"),
        "agent_registration" => ("Agent RERA registration", "एजेंट RERA पंजीकरण"),
        "see_authority" => ("Look it up at", "यहाँ देखें"),
        "qr" => ("QR code from the authority", "प्राधिकरण का QR कोड"),
        "amenities" => ("Amenities", "सुविधाएँ"),
        "photos" => ("Photos", "तस्वीरें"),
        "floor_plan" => ("Floor plan", "फ़्लोर प्लान"),
        "tour" => ("Walk through it", "अंदर से देखें"),
        "tour_title" => ("Walkthrough", "वॉकथ्रू"),
        "tour_open" => ("Walk through it room by room", "कमरा-दर-कमरा अंदर से देखें"),
        "tour_rooms" => ("Rooms, in the order you walk", "कमरे, जिस क्रम में आप चलेंगे"),
        "tour_go" => ("Go to", "यहाँ जाएँ:"),
        "tour_next" => ("Next room", "अगला कमरा"),
        "tour_prev" => ("Previous room", "पिछला कमरा"),
        "tour_plan" => ("Where each room is", "कौन-सा कमरा कहाँ है"),
        "tour_back" => ("Back to the listing", "संपत्ति पर वापस"),
        "tour_how" => (
            "Every photo is the owner's own, of this home as it is. Choose a room in the list, on the plan, or on a photo; each is a link, so the keyboard and a tap both work.",
            "हर तस्वीर मालिक की अपनी है, इसी घर की, जैसा वह है। सूची में, नक्शे पर या तस्वीर पर कोई कमरा चुनें; हर एक लिंक है, इसलिए कीबोर्ड और टैप दोनों से चलता है।",
        ),
        "details" => ("View details", "पूरी जानकारी"),
        "language" => ("Language", "भाषा"),
        "privacy" => ("Privacy", "गोपनीयता"),
        "your_name" => ("Your name", "आपका नाम"),
        "your_phone" => ("Phone number", "फ़ोन नंबर"),
        "your_email" => ("Email (optional)", "ईमेल (वैकल्पिक)"),
        "message" => ("Message (optional)", "संदेश (वैकल्पिक)"),
        "budget" => ("Budget", "बजट"),
        "timeline" => ("When do you plan to buy?", "आप कब खरीदना चाहते हैं?"),
        "loan" => ("Will you need a home loan?", "क्या आपको होम लोन चाहिए?"),
        "visit" => ("Would you like a site visit?", "क्या आप साइट देखने आना चाहेंगे?"),
        "choose" => ("Choose one", "एक चुनें"),
        "within_3" => ("Within 3 months", "3 महीने के अंदर"),
        "within_6" => ("In 3 to 6 months", "3 से 6 महीने में"),
        "later" => ("Later, or just looking", "बाद में, या अभी सिर्फ़ देख रहे हैं"),
        "yes" => ("Yes", "हाँ"),
        "no" => ("No", "नहीं"),
        "not_sure" => ("Not sure yet", "अभी तय नहीं"),
        "up_to" => ("Up to", "अधिकतम"),
        "more_than" => ("More than", "से ज़्यादा"),
        "trap" => ("Leave this empty", "इसे खाली छोड़ें"),
        "required" => ("required", "ज़रूरी"),
        "no_form" => (
            "Call, WhatsApp or email us, and we will answer from there.",
            "हमें कॉल, WhatsApp या ईमेल करें, हम वहीं जवाब देंगे।",
        ),
        "thanks_title" => ("Thank you", "धन्यवाद"),
        "thanks_body" => ("Your enquiry has been sent.", "आपकी पूछताछ भेज दी गई है।"),
        "back_home" => ("Back to the home page", "होम पेज पर वापस जाएँ"),
        "not_found_title" => ("Page not found", "पेज नहीं मिला"),
        "not_found_body" => (
            "This page is not here. It may have been sold or moved.",
            "यह पेज यहाँ नहीं है। हो सकता है वह बिक गया हो या कहीं और हो।",
        ),
        "listing_in" => ("in", "में"),
        "menu" => ("Main", "मुख्य"),
        "said_by" => ("Said by", "कहने वाले"),
        "source_note" => ("Taken from our records", "हमारे रिकॉर्ड से"),
        "sq_ft" => ("sq ft", "वर्ग फ़ुट"),
        _ => ("", ""),
    };
    match lang {
        Lang::En => en,
        Lang::Hi => hi,
    }
}

pub fn kind(lang: Lang, k: Kind) -> &'static str {
    let (en, hi) = match k {
        Kind::Apartment => ("Apartment", "अपार्टमेंट"),
        Kind::Villa => ("Villa", "विला"),
        Kind::RowHouse => ("Row house", "रो हाउस"),
        Kind::Plot => ("Plot", "प्लॉट"),
        Kind::Office => ("Office", "दफ़्तर"),
        Kind::Shop => ("Shop", "दुकान"),
    };
    if lang == Lang::En { en } else { hi }
}

pub fn status(lang: Lang, s: Status) -> &'static str {
    let (en, hi) = match s {
        Status::Ready => ("Ready to move in", "तैयार, रहने लायक"),
        Status::UnderConstruction => ("Under construction", "निर्माणाधीन"),
        Status::NewLaunch => ("New launch", "नया लॉन्च"),
    };
    if lang == Lang::En { en } else { hi }
}

pub fn room(lang: Lang, r: Room) -> &'static str {
    let (en, hi) = match r {
        Room::Exterior => ("Building", "इमारत"),
        Room::LivingRoom => ("Living room", "बैठक"),
        Room::Bedroom => ("Bedroom", "बेडरूम"),
        Room::Kitchen => ("Kitchen", "रसोई"),
        Room::Bathroom => ("Bathroom", "बाथरूम"),
        Room::Balcony => ("Balcony", "बालकनी"),
        Room::View => ("View", "नज़ारा"),
        Room::Amenity => ("Shared amenities", "साझा सुविधाएँ"),
        Room::Entrance => ("Entrance", "प्रवेश"),
        Room::Plot => ("Plot", "प्लॉट"),
        Room::Other => ("Photo", "तस्वीर"),
    };
    if lang == Lang::En { en } else { hi }
}

pub fn amenity(lang: Lang, a: Amenity) -> &'static str {
    let (en, hi) = match a {
        Amenity::Lift => ("Lift", "लिफ़्ट"),
        Amenity::Parking => ("Covered parking", "ढकी पार्किंग"),
        Amenity::PowerBackup => ("Power backup", "पावर बैकअप"),
        Amenity::Security => ("Security", "सुरक्षा"),
        Amenity::Gym => ("Gym", "जिम"),
        Amenity::Pool => ("Swimming pool", "स्विमिंग पूल"),
        Amenity::Garden => ("Garden", "बगीचा"),
        Amenity::ClubHouse => ("Club house", "क्लब हाउस"),
        Amenity::ChildrenPlay => ("Children's play area", "बच्चों के खेलने की जगह"),
        Amenity::PipedGas => ("Piped gas", "पाइप वाली गैस"),
        Amenity::RainwaterHarvesting => ("Rainwater harvesting", "वर्षा जल संचयन"),
        Amenity::Solar => ("Solar panels", "सोलर पैनल"),
    };
    if lang == Lang::En { en } else { hi }
}

pub fn ask_options(lang: Lang, a: Ask) -> Vec<(&'static str, &'static str)> {
    match a {
        Ask::Timeline => {
            vec![("3m", w(lang, "within_3")), ("6m", w(lang, "within_6")), ("later", w(lang, "later"))]
        }
        Ask::Loan | Ask::Visit => {
            vec![("yes", w(lang, "yes")), ("no", w(lang, "no")), ("unsure", w(lang, "not_sure"))]
        }
        Ask::Budget => vec![],
    }
}

const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const MONTHS_HI: [&str; 12] =
    ["जनवरी", "फ़रवरी", "मार्च", "अप्रैल", "मई", "जून", "जुलाई", "अगस्त", "सितंबर", "अक्टूबर", "नवंबर", "दिसंबर"];

/// `2027-06` as `June 2027`.
pub fn month(lang: Lang, ym: &str) -> String {
    let (y, m) = ym.split_once('-').unwrap_or((ym, "1"));
    let i = m.parse::<usize>().unwrap_or(1).clamp(1, 12) - 1;
    match lang {
        Lang::En => format!("{} {y}", MONTHS_EN[i]),
        Lang::Hi => format!("{} {y}", MONTHS_HI[i]),
    }
}

/// Whole rupees with Indian grouping: 1,24,50,000.
pub fn grouped(n: i64) -> String {
    let s = n.abs().to_string();
    let (head, tail) = if s.len() > 3 { s.split_at(s.len() - 3) } else { ("", s.as_str()) };
    let mut parts = Vec::new();
    let mut h = head.to_string();
    while h.len() > 2 {
        let at = h.len() - 2;
        parts.insert(0, h[at..].to_string());
        h.truncate(at);
    }
    if !h.is_empty() {
        parts.insert(0, h);
    }
    let mut out = parts.join(",");
    if !out.is_empty() {
        out.push(',');
    }
    out.push_str(tail);
    if n < 0 { format!("-{out}") } else { out }
}

/// A figure in lakh or crore only when that is exact with at most two decimals; otherwise in full.
/// A price is never rounded on a site.
pub fn price(lang: Lang, m: &Money) -> String {
    let paise = m.minor;
    let unit = |n: i64, per: i64| -> Option<String> {
        let hundredths = n * 100;
        if hundredths % per != 0 {
            return None;
        }
        let v = hundredths / per;
        let (whole, frac) = (v / 100, v % 100);
        Some(match frac {
            0 => whole.to_string(),
            f if f % 10 == 0 => format!("{whole}.{}", f / 10),
            f => format!("{whole}.{f:02}"),
        })
    };
    if paise % 100 != 0 {
        return format!("₹{}.{:02}", grouped(paise / 100), (paise % 100).abs());
    }
    let rupees = paise / 100;
    let (crore, lakh) = match lang {
        Lang::En => ("crore", "lakh"),
        Lang::Hi => ("करोड़", "लाख"),
    };
    if rupees >= 10_000_000
        && let Some(v) = unit(rupees, 10_000_000)
    {
        return format!("₹{v} {crore}");
    }
    if rupees >= 100_000
        && let Some(v) = unit(rupees, 100_000)
    {
        return format!("₹{v} {lakh}");
    }
    format!("₹{}", grouped(rupees))
}

/// `650 sq ft (60.4 m²)`. The square metres are a conversion, to one decimal.
pub fn area(lang: Lang, sqft: u32) -> String {
    // 1 sq ft = 0.09290304 m²; tenths of a square metre, rounded half up, in integers.
    let tenths = (sqft as u64 * 9_290_304 + 5_000_000) / 10_000_000;
    format!("{} {} ({}.{} m²)", grouped(sqft as i64), w(lang, "sq_ft"), tenths / 10, tenths % 10)
}

/// The listing's heading, written by code from its facts: `2 BHK apartment in Baner, Pune`.
pub fn title(lang: Lang, l: &super::model::Listing) -> String {
    let what = match &l.configuration {
        Some(c) if !c.trim().is_empty() => match lang {
            Lang::En => format!("{} {}", c.trim(), kind(lang, l.kind).to_lowercase()),
            Lang::Hi => format!("{} {}", c.trim(), kind(lang, l.kind)),
        },
        _ => kind(lang, l.kind).to_string(),
    };
    let place = if l.city.trim().is_empty() || l.locality.contains(l.city.trim()) {
        l.locality.trim().to_string()
    } else {
        format!("{}, {}", l.locality.trim(), l.city.trim())
    };
    match lang {
        Lang::En => format!("{what} in {place}"),
        Lang::Hi => format!("{place} {} {what}", w(lang, "listing_in")),
    }
}

/// Alt text for a photo, from what it shows and the listing.
pub fn alt(lang: Lang, r: Room, l: &super::model::Listing) -> String {
    format!("{}, {}", room(lang, r), title(lang, l))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inr(r: i64) -> Money {
        Money { minor: r * 100, currency: "INR".into() }
    }
    #[test]
    fn prices_are_exact() {
        assert_eq!(price(Lang::En, &inr(12_500_000)), "₹1.25 crore");
        assert_eq!(price(Lang::En, &inr(8_500_000)), "₹85 lakh");
        assert_eq!(price(Lang::En, &inr(12_450_000)), "₹124.5 lakh");
        assert_eq!(price(Lang::En, &inr(12_456_789)), "₹1,24,56,789");
        assert_eq!(price(Lang::Hi, &inr(20_000_000)), "₹2 करोड़");
        assert_eq!(price(Lang::En, &inr(45_000)), "₹45,000");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(100), "100");
        assert_eq!(grouped(1_234_567), "12,34,567");
    }
    #[test]
    fn areas_convert() {
        assert_eq!(area(Lang::En, 650), "650 sq ft (60.4 m²)");
        assert_eq!(area(Lang::En, 1_200), "1,200 sq ft (111.5 m²)");
    }
}

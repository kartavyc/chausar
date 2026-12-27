//! Which country a workspace is in, and its calling code, for reading numbers typed without one.

use crate::Result;

/// Calling codes by ISO country, and the time zones that settle the country when the workspace
/// has not said. Only used to read numbers typed without their country code.
const PLACES: &[(&str, &str, &[&str])] = &[
    ("IN", "91", &["Asia/Kolkata", "Asia/Calcutta"]),
    ("GB", "44", &["Europe/London"]),
    (
        "US",
        "1",
        &["America/New_York", "America/Chicago", "America/Denver", "America/Los_Angeles", "America/Phoenix"],
    ),
    ("CA", "1", &["America/Toronto", "America/Vancouver"]),
    ("AU", "61", &["Australia/Sydney", "Australia/Melbourne", "Australia/Perth", "Australia/Brisbane"]),
    ("NZ", "64", &["Pacific/Auckland"]),
    ("SG", "65", &["Asia/Singapore"]),
    ("AE", "971", &["Asia/Dubai"]),
    ("DE", "49", &["Europe/Berlin"]),
    ("FR", "33", &["Europe/Paris"]),
    ("NL", "31", &["Europe/Amsterdam"]),
    ("IE", "353", &["Europe/Dublin"]),
    ("ES", "34", &["Europe/Madrid"]),
    ("IT", "39", &["Europe/Rome"]),
    ("ZA", "27", &["Africa/Johannesburg"]),
    ("KE", "254", &["Africa/Nairobi"]),
    ("NG", "234", &["Africa/Lagos"]),
    ("PK", "92", &["Asia/Karachi"]),
    ("BD", "880", &["Asia/Dhaka"]),
    ("LK", "94", &["Asia/Colombo"]),
    ("NP", "977", &["Asia/Kathmandu"]),
    ("MY", "60", &["Asia/Kuala_Lumpur"]),
    ("ID", "62", &["Asia/Jakarta"]),
    ("PH", "63", &["Asia/Manila"]),
    ("JP", "81", &["Asia/Tokyo"]),
    ("BR", "55", &["America/Sao_Paulo"]),
    ("MX", "52", &["America/Mexico_City"]),
];
/// How an international number is written at home, without its calling code (`+919812398123` is
/// `9812398123`). For clearing text only: never hash or compare it, it could be a stranger's.
pub fn national(key: &str) -> Option<String> {
    let d = key.strip_prefix('+')?;
    let cc = PLACES.iter().map(|p| p.1).filter(|cc| d.starts_with(cc)).max_by_key(|cc| cc.len())?;
    Some(d[cc.len()..].to_string()).filter(|n| n.len() >= 6)
}

/// The workspace's country: its `country` setting, else the one its time zone belongs to.
pub fn country(setting: Option<&str>, timezone: &str) -> Option<&'static str> {
    match setting {
        Some(c) => PLACES.iter().find(|p| p.0.eq_ignore_ascii_case(c.trim())).map(|p| p.0),
        None => PLACES.iter().find(|p| p.2.contains(&timezone)).map(|p| p.0),
    }
}
pub fn calling_code(setting: Option<&str>, timezone: &str) -> Option<&'static str> {
    let c = country(setting, timezone)?;
    PLACES.iter().find(|p| p.0 == c).map(|p| p.1)
}
/// The calling code for a workspace, from its settings and time zone.
pub fn calling_code_of(c: &rusqlite::Connection, ws: &str) -> Result<Option<&'static str>> {
    let w = crate::base::workspace(c, ws)?;
    Ok(calling_code(w.settings.get("country").and_then(|v| v.as_str()), &w.timezone))
}

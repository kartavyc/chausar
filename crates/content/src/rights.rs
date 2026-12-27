//! Rights, consent and provenance. Whether an asset may be used somewhere is decided here, in
//! code, from what the owner recorded; nothing is guessed and a model is never asked.

use chausar_kernel::Ms;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where a piece of work may appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    /// Organic posts on social networks.
    Social,
    /// Paid advertising.
    Ads,
    /// Websites and listings.
    Web,
    /// Printed material.
    Print,
    /// Television, radio, cinema.
    Broadcast,
    /// Inside the business only.
    Internal,
}
impl Use {
    pub fn label(self) -> &'static str {
        match self {
            Use::Social => "social posts",
            Use::Ads => "paid ads",
            Use::Web => "websites",
            Use::Print => "print",
            Use::Broadcast => "broadcast",
            Use::Internal => "internal use",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    /// Nobody has asked yet.
    #[default]
    Unknown,
    /// Said yes, nothing written.
    Verbal,
    /// A signed release or a written message is on record.
    Written,
    /// A parent or guardian agreed in writing for a minor.
    Guardian,
    /// Said no. The asset must not be published.
    Refused,
}

/// Someone who can be recognised in the asset.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Person {
    pub name: String,
    pub consent: Consent,
    /// Asset or business object holding the signed release or message.
    pub evidence: Option<String>,
    /// Uses this person agreed to. Empty means whatever the asset allows.
    pub uses: Vec<Use>,
    pub expires_at: Option<Ms>,
}

/// Who owns an asset, under which licence, who appears in it and where it may be used.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Rights {
    /// Person or business that owns the copyright.
    pub owner: Option<String>,
    /// `owned`, `commissioned`, an SPDX-style id such as `CC-BY-4.0`, `stock`, or `generated`.
    pub licence: Option<String>,
    /// Required credit line, if the licence asks for one.
    pub attribution: Option<String>,
    /// Where it came from.
    pub source_url: Option<String>,
    pub people: Vec<Person>,
    /// Uses the licence allows. Empty means not recorded yet.
    pub uses: Vec<Use>,
    pub expires_at: Option<Ms>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Imported,
    /// Made by an AI provider or local model.
    Generated,
    /// Made by Chausar's renderer from other assets.
    Rendered,
    /// Recorded on this computer (voiceover, screen).
    Recorded,
}

/// Where an asset came from. Generated and virtually staged media carry it into every export.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Provenance {
    pub origin: Origin,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub prompt: Option<String>,
    pub generation_id: Option<String>,
    pub project_id: Option<String>,
    pub render_id: Option<String>,
    /// Assets this one was made from.
    pub derived_from: Vec<String>,
    /// Furniture, decor or views were added or changed digitally.
    pub virtually_staged: bool,
    /// Anything about it was synthesised: true for generated media and anything made from it.
    pub synthetic: bool,
}
impl Provenance {
    pub fn needs_disclosure(&self) -> bool {
        self.synthetic || self.virtually_staged || self.origin == Origin::Generated
    }
}

/// One reason an asset cannot be used somewhere, in plain words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    pub asset_id: String,
    /// `licence`, `consent`, `use`, `expired`.
    pub kind: String,
    pub message: String,
    /// Blocking problems stop an export; the rest are warnings.
    pub blocking: bool,
}

/// Check one asset for one use. `internal` use only needs the asset not to be refused or expired.
pub fn check(asset_id: &str, rights: &Rights, provenance: &Provenance, use_: Use, now: Ms) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut add = |kind: &str, blocking: bool, message: String| {
        out.push(Problem { asset_id: asset_id.into(), kind: kind.into(), message, blocking })
    };
    if rights.expires_at.is_some_and(|t| t <= now) {
        add("expired", true, "The licence for this asset has ended.".into());
    }
    let generated = provenance.origin == Origin::Generated || provenance.origin == Origin::Rendered;
    if use_ != Use::Internal {
        if rights.licence.is_none() && !generated {
            add("licence", true, "Nobody has recorded who owns this asset or under which licence.".into());
        }
        if !rights.uses.is_empty() && !rights.uses.contains(&use_) {
            add("use", true, format!("The licence does not cover {}.", use_.label()));
        }
        if rights.licence.as_deref().is_some_and(|l| l.starts_with("CC-BY")) && rights.attribution.is_none() {
            add("licence", false, "This licence asks for a credit line. Add the attribution.".into());
        }
    }
    for p in &rights.people {
        let who = if p.name.is_empty() { "Someone in it".to_string() } else { p.name.clone() };
        match p.consent {
            Consent::Refused => add("consent", true, format!("{who} said no to being shown.")),
            Consent::Unknown if use_ != Use::Internal => {
                add("consent", true, format!("{who} has not agreed to appear in public work."))
            }
            Consent::Verbal if matches!(use_, Use::Ads | Use::Broadcast | Use::Print) => add(
                "consent",
                true,
                format!("{who} only agreed verbally. Paid and printed use needs written consent."),
            ),
            _ => {}
        }
        if p.expires_at.is_some_and(|t| t <= now) {
            add("consent", true, format!("{who}'s consent has ended."));
        }
        if !p.uses.is_empty() && !p.uses.contains(&use_) && use_ != Use::Internal {
            add("consent", true, format!("{who} did not agree to {}.", use_.label()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_licence_blocks_public_use_but_not_internal() {
        let r = Rights::default();
        let p = Provenance::default();
        assert!(check("a", &r, &p, Use::Social, 0).iter().any(|x| x.blocking && x.kind == "licence"));
        assert!(check("a", &r, &p, Use::Internal, 0).is_empty());
    }

    #[test]
    fn verbal_consent_is_not_enough_for_ads() {
        let r = Rights {
            licence: Some("owned".into()),
            people: vec![Person { name: "Asha".into(), consent: Consent::Verbal, ..Default::default() }],
            ..Default::default()
        };
        let p = Provenance::default();
        assert!(check("a", &r, &p, Use::Social, 0).is_empty());
        let ads = check("a", &r, &p, Use::Ads, 0);
        assert_eq!(ads.len(), 1);
        assert!(ads[0].message.contains("written consent"));
    }

    #[test]
    fn licence_scope_and_expiry() {
        let r = Rights {
            licence: Some("CC-BY-4.0".into()),
            attribution: Some("Photo: R. Rao".into()),
            uses: vec![Use::Web],
            expires_at: Some(100),
            ..Default::default()
        };
        let p = Provenance::default();
        assert!(check("a", &r, &p, Use::Web, 50).is_empty());
        assert_eq!(check("a", &r, &p, Use::Print, 50).len(), 1);
        assert!(check("a", &r, &p, Use::Web, 100).iter().any(|x| x.kind == "expired"));
    }
}

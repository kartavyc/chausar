//! What a site is made from: typed records, not markup. Everything a visitor reads is either a
//! fact from these records, written out by code in each language, or a text a person approved.

use chausar_kernel::{Error, Money, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    En,
    Hi,
}
impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Hi => "hi",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Hi => "हिन्दी",
        }
    }
}

/// The four designs. They differ in type, scale, spacing and layout, not only in colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SiteStyle")]
pub enum Style {
    /// Clean sans-serif grid, white, listings as a compact list. For brokers with many listings.
    #[default]
    Plain,
    /// Serif headings on warm paper, numbered listings, facts set like a ledger. For an established firm.
    Ledger,
    /// Soft and rounded, big photos on tinted sections. For family homes and new launches.
    Courtyard,
    /// Dark, large type, photos edge to edge. For a premium project.
    Tower,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Design {
    pub style: Style,
    /// The client's brand colour, `#RRGGBB`. Adjusted by code until text on it is readable.
    pub brand: Option<String>,
}

/// A registration with the state's real estate authority.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Registration {
    pub number: String,
    /// The authority's name as it writes it, such as `MahaRERA`.
    pub authority: String,
    /// The authority's website, `https://...`, shown beside the number.
    pub website: String,
    /// The day someone looked the number up on the authority's site, `YYYY-MM-DD`.
    pub checked_on: Option<String>,
    /// The authority's own QR code for this registration, as a library picture. Chausar never draws one.
    pub qr: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Business {
    pub name: String,
    /// With country code, such as `+91 98220 12345`.
    pub phone: String,
    /// WhatsApp number with country code, when it takes enquiries.
    pub whatsapp: Option<String>,
    pub email: Option<String>,
    /// Where the office is, in words people use: `Baner, Pune`. Never a home address.
    pub office: String,
    pub city: String,
    /// The Indian state, as its authority names it.
    pub state: String,
    /// The broker's own registration as an agent, where they have one.
    pub agent_registration: Option<Registration>,
    /// Logo from the content library.
    pub logo: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Apartment,
    Villa,
    RowHouse,
    Plot,
    Office,
    Shop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Ready,
    UnderConstruction,
    NewLaunch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Room {
    #[default]
    Exterior,
    LivingRoom,
    Bedroom,
    Kitchen,
    Bathroom,
    Balcony,
    View,
    Amenity,
    Entrance,
    Plot,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Amenity {
    Lift,
    Parking,
    PowerBackup,
    Security,
    Gym,
    Pool,
    Garden,
    ClubHouse,
    ChildrenPlay,
    PipedGas,
    RainwaterHarvesting,
    Solar,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Photo {
    /// A picture in the content library, cleared for use on the web.
    pub asset_id: String,
    /// What it shows; the alt text is written from this and the listing, in every language.
    pub room: Room,
}

/// A place on a picture, in percent of its width and height from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
}
impl Spot {
    fn inside(&self) -> bool {
        (0.0..=100.0).contains(&self.x) && (0.0..=100.0).contains(&self.y)
    }
}

/// A way from one room of a walkthrough to another, where it shows on the room's photo.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Door {
    /// The id of the room it leads to.
    pub to: String,
    pub at: Spot,
}

/// One stop of a listing's walkthrough: the client's own photo of a room, in the order a visitor
/// walks, with the ways to other rooms and its place on the floor plan.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TourRoom {
    /// Short and stable, letters, digits and hyphens.
    pub id: String,
    pub room: Room,
    /// The client's own name for it, such as `Master bedroom`, shown as written.
    pub name: Option<String>,
    /// A picture in the content library, cleared for use on the web.
    pub photo: String,
    pub doors: Vec<Door>,
    /// Where the room is on the listing's floor plan, when there is one.
    pub on_plan: Option<Spot>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Listing {
    /// Short and stable, letters, digits and hyphens: it becomes the page's address.
    pub id: String,
    /// The business record this listing comes from, when there is one.
    pub record_id: Option<String>,
    /// The project's name, a proper noun, shown as written.
    pub project: Option<String>,
    pub kind: Kind,
    /// Such as `2 BHK`. Shown as written.
    pub configuration: Option<String>,
    /// Carpet area in square feet, from the approved documents.
    pub carpet_sqft: Option<u32>,
    pub price: Option<Money>,
    pub locality: String,
    pub city: String,
    pub status: Status,
    /// Expected possession, `YYYY-MM`.
    pub possession: Option<String>,
    pub registration: Option<Registration>,
    /// The record says a registration is required to advertise this listing. Without a number it is
    /// held back from the site.
    pub registration_required: bool,
    pub photos: Vec<Photo>,
    pub floor_plan: Option<String>,
    pub amenities: Vec<Amenity>,
    pub featured: bool,
    /// A walkthrough of the listing, room by room in the order a visitor walks. Empty for none.
    pub tour: Vec<TourRoom>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimKind {
    /// Words a customer gave and agreed to have shown.
    Testimonial,
    /// A number about the business, such as homes sold.
    Figure,
    Award,
}

/// Where a claim comes from: a business record someone can open.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Source {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    /// What the record is, in words, for the owner.
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub id: String,
    pub kind: ClaimKind,
    pub source: Source,
    /// For a testimonial, how the person agreed to be named, such as `Anita, Wakad`.
    #[serde(default)]
    pub by: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Hero,
    Featured,
    Listings,
    About,
    Claims,
    Contact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FormMode {
    /// Posts to this Chausar's own https address (`POST /f/{key}`).
    #[default]
    Chausar,
    /// Posts to the client's own form or mail service, at `action`.
    Service,
    /// No form: call, WhatsApp and email links only.
    LinksOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Budget,
    Timeline,
    Loan,
    Visit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FormSettings {
    pub mode: FormMode,
    /// For `service`: the https address the client's form service gave them.
    pub action: Option<String>,
    /// Questions that help the client call back the right people first.
    pub asks: Vec<Ask>,
    /// Budget bands, as upper limits, in the listing currency. The last band is "more".
    pub budget_bands: Vec<Money>,
}
impl Default for FormSettings {
    fn default() -> Self {
        Self {
            mode: FormMode::Chausar,
            action: None,
            asks: vec![Ask::Budget, Ask::Timeline, Ask::Loan, Ask::Visit],
            budget_bands: vec![],
        }
    }
}

/// The whole record, stored as one JSON body and kept with every version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SiteBody {
    pub business: Business,
    /// The first is the main language, at the site's root. English is always included.
    pub languages: Vec<Lang>,
    pub design: Design,
    /// The order of the home page's sections. A model may propose it; code checks it.
    pub home: Vec<Section>,
    pub listings: Vec<Listing>,
    pub claims: Vec<Claim>,
    pub form: FormSettings,
    /// Where the site will live, such as `www.kalyanihomes.in`, for addresses in the sitemap.
    pub domain: Option<String>,
}
impl Default for SiteBody {
    fn default() -> Self {
        Self {
            business: Business::default(),
            languages: vec![Lang::En, Lang::Hi],
            design: Design::default(),
            home: vec![Section::Hero, Section::Featured, Section::About, Section::Claims, Section::Contact],
            listings: vec![],
            claims: vec![],
            form: FormSettings::default(),
            domain: None,
        }
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 60
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
}

impl SiteBody {
    /// Shape rules that hold for any site. What is missing for a handover is a finding, not this.
    pub fn validate(&mut self) -> Result<()> {
        if !self.languages.contains(&Lang::En) {
            self.languages.insert(0, Lang::En);
        }
        self.languages.dedup();
        if self.home.first() != Some(&Section::Hero) {
            self.home.retain(|s| *s != Section::Hero);
            self.home.insert(0, Section::Hero);
        }
        if !self.home.contains(&Section::Contact) {
            self.home.push(Section::Contact);
        }
        let mut seen = std::collections::BTreeSet::new();
        for (i, s) in self.home.iter().enumerate() {
            if !seen.insert(*s) {
                return Err(Error::invalid(format!(
                    "The home page lists one section twice (place {}).",
                    i + 1
                )));
            }
        }
        let mut ids = std::collections::BTreeSet::new();
        for l in &self.listings {
            if !valid_id(&l.id) {
                return Err(Error::invalid(format!(
                    "\"{}\" cannot be a listing's id. Use small letters, digits and hyphens.",
                    l.id
                )));
            }
            if !ids.insert(l.id.clone()) {
                return Err(Error::invalid(format!("Two listings have the id {}.", l.id)));
            }
            if let Some(p) = &l.price
                && (p.minor <= 0 || p.currency != "INR")
            {
                return Err(Error::invalid(format!(
                    "The price of {} must be more than zero, in rupees.",
                    l.id
                )));
            }
            let rooms: Vec<&str> = l.tour.iter().map(|r| r.id.as_str()).collect();
            for (n, r) in l.tour.iter().enumerate() {
                if !valid_id(&r.id) || rooms[..n].contains(&r.id.as_str()) {
                    let (room, listing) = (&r.id, &l.id);
                    return Err(Error::invalid(format!(
                        "\"{room}\" cannot be a room's id in the walkthrough of {listing}, or is used twice."
                    )));
                }
                if r.photo.trim().is_empty() {
                    let (room, listing) = (&r.id, &l.id);
                    return Err(Error::invalid(format!(
                        "Room {room} of the walkthrough of {listing} has no photo."
                    )));
                }
                if let Some(d) = r.doors.iter().find(|d| !rooms.contains(&d.to.as_str()) || d.to == r.id) {
                    let (room, listing, to) = (&r.id, &l.id, &d.to);
                    return Err(Error::invalid(format!(
                        "In the walkthrough of {listing}, room {room} has a way to {to}, which is not another room of it."
                    )));
                }
                if r.doors.iter().any(|d| !d.at.inside()) || r.on_plan.is_some_and(|s| !s.inside()) {
                    let (room, listing) = (&r.id, &l.id);
                    return Err(Error::invalid(format!(
                        "In the walkthrough of {listing}, a place on room {room} is outside its picture. Give it in percent, from 0 to 100."
                    )));
                }
            }
            if let Some(d) = &l.possession
                && !(d.len() == 7
                    && d.as_bytes()[4] == b'-'
                    && d[..4].parse::<u32>().is_ok()
                    && d[5..].parse::<u32>().is_ok_and(|m| (1..=12).contains(&m)))
            {
                return Err(Error::invalid(format!(
                    "Write the possession of {} as year and month, like 2027-06.",
                    l.id
                )));
            }
        }
        let mut cids = std::collections::BTreeSet::new();
        for c in &self.claims {
            if !valid_id(&c.id) || !cids.insert(c.id.clone()) {
                return Err(Error::invalid(format!(
                    "\"{}\" cannot be a claim's id, or is used twice.",
                    c.id
                )));
            }
        }
        if let Some(d) = &self.domain {
            let d = d.trim().trim_start_matches("https://").trim_end_matches('/').to_string();
            if d.is_empty() || d.contains('/') || d.contains(' ') || !d.contains('.') {
                return Err(Error::invalid("Write the domain alone, like www.example.in."));
            }
            self.domain = Some(d);
        }
        if let Some(hex) = &self.design.brand
            && super::design::parse_hex(hex).is_none()
        {
            return Err(Error::invalid(format!("\"{hex}\" is not a colour. Use a code like #1F6FEB.")));
        }
        Ok(())
    }
    /// Listings that go on the site, and those held back with why.
    pub fn shown(&self) -> (Vec<&Listing>, Vec<(&Listing, Hold)>) {
        let mut shown = vec![];
        let mut held = vec![];
        for l in &self.listings {
            let number = l.registration.as_ref().is_some_and(|r| !r.number.trim().is_empty());
            let checked = l.registration.as_ref().is_some_and(|r| r.checked_on.is_some());
            if l.registration_required && !number {
                held.push((l, Hold::NoRegistration));
            } else if l.registration_required && !checked {
                held.push((l, Hold::NotChecked));
            } else {
                shown.push(l);
            }
        }
        (shown, held)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// The record says a registration is required and none is given.
    NoRegistration,
    /// The number is there but nobody has looked it up on the authority's site.
    NotChecked,
}

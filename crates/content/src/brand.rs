//! Brand kits: logos, colours, fonts, voice, and what to do and avoid. Templates and renders
//! refer to `brand.*` tokens so one change to the kit reaches every design.

use crate::assets;
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{ById, Ctx, Error, Ms, NewEvent, Op, Result, Setup, Tx, json_col, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct BrandLogo {
    /// `primary`, `mark`, `light` or any name.
    pub name: String,
    pub asset_id: String,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct BrandColour {
    pub name: String,
    /// `#RRGGBB` or `#RRGGBBAA`.
    pub hex: String,
    /// `primary`, `secondary`, `accent`, `background` or `text`.
    pub role: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct BrandFont {
    /// `heading`, `body` or `accent`.
    pub role: String,
    /// Family name installed on this computer, such as `Avenir Next`.
    pub family: String,
    /// A font file in the library, used instead of an installed family.
    pub asset_id: Option<String>,
    /// 100 to 900.
    pub weight: Option<u16>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct BrandKit {
    pub name: String,
    pub tagline: Option<String>,
    pub website: Option<String>,
    /// Social handle, such as `@mehta.homes`.
    pub handle: Option<String>,
    pub logos: Vec<BrandLogo>,
    pub colours: Vec<BrandColour>,
    pub fonts: Vec<BrandFont>,
    /// How the brand sounds, for writing captions and scripts.
    pub voice: Option<String>,
    pub dos: Vec<String>,
    pub donts: Vec<String>,
    /// Legal lines that must appear on ads, such as a registration number.
    pub disclaimers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Brand {
    pub id: String,
    pub version: i64,
    pub kit: BrandKit,
    pub updated_at: Ms,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct BrandSave {
    pub id: Option<String>,
    /// The version you edited; a newer saved version is a conflict.
    pub version: Option<i64>,
    pub kit: BrandKit,
}

fn load(r: &rusqlite::Row) -> rusqlite::Result<Brand> {
    Ok(Brand {
        id: r.get("id")?,
        version: r.get("version")?,
        kit: json_col(r, "body")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Brand> {
    c.query_row("SELECT * FROM content_brands WHERE id=? AND workspace_id=?", params![id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("brand kit", id))
}
/// The named kit, or the workspace's first one.
pub fn resolve(c: &rusqlite::Connection, ws: &str, id: Option<&str>) -> Result<Option<Brand>> {
    match id {
        Some(id) => get(c, ws, id).map(Some),
        None => Ok(c
            .query_row(
                "SELECT * FROM content_brands WHERE workspace_id=? ORDER BY created_at LIMIT 1",
                [ws],
                load,
            )
            .optional()?),
    }
}

pub fn valid_hex(h: &str) -> bool {
    let h = h.trim_start_matches('#');
    (h.len() == 6 || h.len() == 8) && h.bytes().all(|b| b.is_ascii_hexdigit())
}

fn save(tx: &Tx, ws: &str, i: BrandSave) -> Result<Brand> {
    let kit = i.kit;
    if kit.name.trim().is_empty() {
        return Err(Error::invalid("Give the brand a name."));
    }
    if let Some(c) = kit.colours.iter().find(|c| !valid_hex(&c.hex)) {
        return Err(Error::invalid(format!("\"{}\" is not a colour. Use a code like #1F6FEB.", c.hex)));
    }
    for l in &kit.logos {
        let a = assets::get(tx, ws, &l.asset_id)?;
        if a.kind != assets::AssetKind::Image {
            return Err(Error::invalid(format!("The {} logo must be a picture.", l.name)));
        }
    }
    let body = serde_json::to_string(&kit)?;
    let id = match i.id {
        Some(id) => {
            let old = get(tx, ws, &id)?;
            if i.version.is_some_and(|v| v != old.version) {
                return Err(Error::conflict("Someone changed this brand kit since you opened it.")
                    .recovery("Reload it, then make your change again."));
            }
            tx.execute(
                "UPDATE content_brands SET name=?, body=?, version=version+1, updated_at=? WHERE id=?",
                params![kit.name, body, tx.now, id],
            )?;
            id
        }
        None => {
            let id = new_id("brd");
            tx.execute(
                "INSERT INTO content_brands(id,workspace_id,name,body,version,created_at,updated_at) VALUES(?,?,?,?,1,?,?)",
                params![id, ws, kit.name, body, tx.now, tx.now],
            )?;
            id
        }
    };
    tx.emit(NewEvent::new(ws, "content", "brand_saved", &id, json!({"name": kit.name})))?;
    get(tx, ws, &id)
}

impl BrandKit {
    /// A colour by role, then by name.
    pub fn colour(&self, key: &str) -> Option<&str> {
        self.colours
            .iter()
            .find(|c| c.role.as_deref() == Some(key))
            .or_else(|| self.colours.iter().find(|c| c.name.eq_ignore_ascii_case(key)))
            .map(|c| c.hex.as_str())
    }
    pub fn font(&self, role: &str) -> Option<&BrandFont> {
        self.fonts.iter().find(|f| f.role == role).or_else(|| self.fonts.first())
    }
    pub fn logo(&self, name: Option<&str>) -> Option<&str> {
        match name {
            Some(n) => self.logos.iter().find(|l| l.name == n).map(|l| l.asset_id.as_str()),
            None => self.logos.first().map(|l| l.asset_id.as_str()),
        }
    }
    /// Replace `{{brand.name}}`, `{{brand.tagline}}`, `{{brand.website}}` and `{{brand.handle}}`.
    pub fn fill(&self, text: &str) -> String {
        text.replace("{{brand.name}}", &self.name)
            .replace("{{brand.tagline}}", self.tagline.as_deref().unwrap_or(""))
            .replace("{{brand.website}}", self.website.as_deref().unwrap_or(""))
            .replace("{{brand.handle}}", self.handle.as_deref().unwrap_or(""))
    }
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(Op::read("content.brands", "List brand kits"), |c: Ctx, _: chausar_kernel::Empty| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let mut st =
                db.prepare_cached("SELECT * FROM content_brands WHERE workspace_id=? ORDER BY created_at")?;
            Ok(st.query_map([&ws], load)?.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    });
    o.add(
        Op::read("content.brand_get", "Read a brand kit").describe("Logos, colours, fonts, voice, and the brand's do and do not lists. Read it before writing or designing anything for the brand."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| get(db, &ws, &i.id))
        },
    );
    o.add(
        Op::write("content.brand_save", "Save a brand kit").describe(
            "Create or change a brand kit. Logos are image assets; colours are hex codes with roles (primary, secondary, accent, background, text); fonts have roles (heading, body). Templates use these everywhere.",
        ),
        |c: Ctx, i: BrandSave| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| save(tx, &ws, i))
        },
    );
}

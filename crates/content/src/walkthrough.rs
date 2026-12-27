//! Property walkthroughs from approved photos and panoramas: a video with camera moves (through
//! the normal video renderer) and a self-contained web page with a 360-degree viewer and room to
//! room navigation. Anything virtually staged or generated is disclosed on both.

use crate::assets::{self, AssetKind, NewAsset};
use crate::image::encode;
use crate::image::{Align, Rect, TextStyle, VAlign};
use crate::projects::{self, ProjectKind, ProjectState};
use crate::rights::{self, Origin, Provenance, Rights, Use};
use crate::store;
use crate::video::timeline::{Clip, Frame, Motion, Timeline, Track, TrackKind, Transition, TransitionKind};
use base64::Engine as _;
use chausar_kernel::{Code, Ctx, Error, Ms, Op, Result, Setup, rusqlite::Connection};
use image::imageops::FilterType;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Hotspot {
    /// Room to go to.
    pub to: String,
    /// Direction in the panorama, degrees: yaw 0 is the panorama's centre, pitch 0 the horizon.
    pub yaw: f32,
    pub pitch: f32,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Room {
    pub id: String,
    pub name: String,
    /// Photos in order.
    pub photos: Vec<String>,
    /// An equirectangular 360-degree photo, twice as wide as tall.
    pub panorama: Option<String>,
    pub note: Option<String>,
    pub hotspots: Vec<Hotspot>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Walkthrough {
    pub property: String,
    /// Area or neighbourhood only; never a full address in public material.
    pub area: Option<String>,
    pub price: Option<String>,
    pub details: Vec<String>,
    pub rooms: Vec<Room>,
    pub seconds_per_photo: Option<f32>,
    pub music: Option<String>,
    pub voiceover: Option<String>,
    /// Frame size for the video. Default `instagram_story`.
    pub preset: Option<String>,
    /// Overrides the automatic disclosure.
    pub disclosure: Option<String>,
}
impl Walkthrough {
    pub fn parse(v: &Value) -> Result<Walkthrough> {
        let w: Walkthrough = serde_json::from_value(v.clone()).map_err(|e| Error::invalid(e.to_string()))?;
        let ids: Vec<&str> = w.rooms.iter().map(|r| r.id.as_str()).collect();
        for r in &w.rooms {
            if r.id.is_empty() {
                return Err(Error::invalid("Every room needs an id."));
            }
            if let Some(h) = r.hotspots.iter().find(|h| !ids.contains(&h.to.as_str())) {
                return Err(Error::invalid(format!(
                    "{} links to a room that is not there ({}).",
                    r.name, h.to
                )));
            }
        }
        Ok(w)
    }
    fn asset_ids(&self) -> Vec<String> {
        self.rooms.iter().flat_map(|r| r.photos.iter().cloned().chain(r.panorama.clone())).collect()
    }
}

/// A timeline: each photo with a slow camera move, room names as titles, crossfades, music
/// ducked under narration, and a closing card with the property and price.
pub fn to_timeline(ctx: &Ctx, w: &Walkthrough) -> Result<Timeline> {
    let ws = ctx.workspace()?.to_string();
    let (width, height) = crate::presets::find(w.preset.as_deref().unwrap_or("instagram_story"))
        .map_or((1080, 1920), |p| (p.width, p.height));
    let per = (w.seconds_per_photo.unwrap_or(3.5).clamp(1.0, 20.0) * 1000.0) as i64;
    let fade = 500;
    let (mut main, mut titles) = (Vec::new(), Vec::new());
    let mut at = 0i64;
    let mut n = 0usize;
    let moves = [
        ((0.35, 0.5, 1.15), (0.65, 0.5, 1.15)),
        ((0.5, 0.5, 1.0), (0.5, 0.45, 1.2)),
        ((0.65, 0.5, 1.15), (0.35, 0.5, 1.15)),
        ((0.5, 0.45, 1.2), (0.5, 0.5, 1.0)),
    ];
    let title_style = TextStyle {
        size: Some(64.0),
        weight: Some(700),
        colour: Some("#FFFFFF".into()),
        background: Some("#00000080".into()),
        padding: Some(20.0),
        radius: Some(16.0),
        valign: VAlign::Top,
        ..Default::default()
    };
    // As large as the room's name above it: a customer must see the label as readily as the title.
    let label_style = TextStyle {
        size: title_style.size,
        weight: title_style.weight,
        colour: Some("#78350F".into()),
        background: Some("#FEF3C7".into()),
        padding: title_style.padding,
        radius: title_style.radius,
        align: Align::Centre,
        valign: VAlign::Top,
        ..Default::default()
    };
    let mut labels = Vec::new();
    let mut staged_rooms: Vec<String> = Vec::new();
    for room in &w.rooms {
        for photo in room.photos.iter().chain(room.panorama.iter()) {
            let a = ctx.read(|c| assets::get(c, &ws, photo))?;
            if a.kind != AssetKind::Image {
                return Err(Error::invalid(format!("{} in {} is not a photo.", a.name, room.name)));
            }
            // A panorama is shown as a slow turn across a narrow slice of it, where its lines
            // are nearly straight, rather than squeezed whole into the frame.
            let pano = room.panorama.as_ref() == Some(photo);
            let ((fx, fy, fz), (tx, ty, tz)) =
                if pano { ((0.3, 0.5, 1.7), (0.7, 0.5, 1.7)) } else { moves[n % moves.len()] };
            let start = if n == 0 { 0 } else { at - fade };
            main.push(Clip {
                id: format!("p{n}"),
                asset_id: Some(photo.clone()),
                start_ms: start,
                duration_ms: Some(per),
                motion: Some(Motion {
                    from: Frame { x: fx, y: fy, zoom: fz },
                    to: Frame { x: tx, y: ty, zoom: tz },
                }),
                transition: (n > 0).then_some(Transition { kind: TransitionKind::Crossfade, ms: fade }),
                ..Default::default()
            });
            // Every shot says which room it is, so no room is left unnamed.
            titles.push(Clip {
                id: format!("t{n}"),
                text: Some(room.name.clone()),
                // Inside the crossfades, so two rooms' names never show at once.
                start_ms: start + if n == 0 { 200 } else { fade },
                duration_ms: Some(per - fade - if n == 0 { 200 } else { fade }),
                rect: Some(Rect { x: 0.06, y: 0.07, w: 0.88, h: 0.12 }),
                style: Some(title_style.clone()),
                ..Default::default()
            });
            // Only the shots that were staged or generated carry the label, for as long as they show.
            let label = if a.provenance.virtually_staged {
                Some("Virtually staged")
            } else if a.provenance.origin == Origin::Generated {
                Some("AI-generated image")
            } else {
                None
            };
            if let Some(text) = label {
                if a.provenance.virtually_staged && !staged_rooms.contains(&room.name) {
                    staged_rooms.push(room.name.clone());
                }
                labels.push(Clip {
                    id: format!("l{n}"),
                    text: Some(text.into()),
                    start_ms: start,
                    duration_ms: Some(per),
                    rect: Some(Rect { x: 0.06, y: 0.2, w: 0.88, h: 0.12 }),
                    style: Some(label_style.clone()),
                    ..Default::default()
                });
            }
            at = start + per;
            n += 1;
        }
    }
    if n == 0 {
        return Err(Error::invalid("Add at least one photo to a room."));
    }
    let closing = [Some(w.property.clone()), area_line(&w.property, w.area.as_deref()), w.price.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
    let last = (at - per).max(0) + per / 3;
    titles.push(Clip {
        id: "closing".into(),
        text: Some(closing),
        start_ms: last,
        duration_ms: Some(per - per / 3),
        rect: Some(Rect { x: 0.08, y: 0.58, w: 0.84, h: 0.25 }),
        style: Some(TextStyle {
            size: Some(70.0),
            weight: Some(800),
            colour: Some("#FFFFFF".into()),
            background: Some("#000000A0".into()),
            padding: Some(28.0),
            radius: Some(18.0),
            ..Default::default()
        }),
        ..Default::default()
    });
    if let Some(note) = staged_note(&staged_rooms) {
        titles.push(Clip {
            id: "closing-note".into(),
            text: Some(note),
            start_ms: last,
            duration_ms: Some(per - per / 3),
            rect: Some(Rect { x: 0.08, y: 0.85, w: 0.84, h: 0.12 }),
            style: Some(TextStyle { align: Align::Centre, valign: VAlign::Top, ..label_style.clone() }),
            ..Default::default()
        });
    }
    let mut tracks = vec![
        Track { id: "main".into(), kind: TrackKind::Video, clips: main, ..Default::default() },
        Track { id: "titles".into(), kind: TrackKind::Text, clips: titles, ..Default::default() },
        Track { id: "labels".into(), kind: TrackKind::Text, clips: labels, ..Default::default() },
    ];
    if let Some(v) = &w.voiceover {
        tracks.push(Track {
            id: "voice".into(),
            kind: TrackKind::Voiceover,
            clips: vec![Clip {
                id: "vo".into(),
                asset_id: Some(v.clone()),
                start_ms: 500,
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    if let Some(m) = &w.music {
        tracks.push(Track {
            id: "music".into(),
            kind: TrackKind::Music,
            duck: true,
            volume: Some(0.5),
            clips: vec![Clip {
                id: "mu".into(),
                asset_id: Some(m.clone()),
                out_ms: Some(at),
                fade_in_ms: 800,
                fade_out_ms: 1500,
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    Ok(Timeline {
        width,
        height,
        fps: 30,
        tracks,
        disclosure: w.disclosure.clone(),
        labelled_in_place: true,
        ..Default::default()
    })
}

/// The area, without the parts the property's name already says.
fn area_line(property: &str, area: Option<&str>) -> Option<String> {
    let p = property.to_lowercase();
    let rest: Vec<&str> =
        area?.split(',').map(str::trim).filter(|a| !a.is_empty() && !p.contains(&a.to_lowercase())).collect();
    (!rest.is_empty()).then(|| rest.join(", "))
}

/// Which rooms were virtually staged, said in words for the closing card and the page.
fn staged_note(rooms: &[String]) -> Option<String> {
    match rooms {
        [] => None,
        [one] => Some(format!("The {} is virtually staged", one.to_lowercase())),
        many => Some(format!(
            "Virtually staged: {}",
            many.iter().map(|r| r.to_lowercase()).collect::<Vec<_>>().join(", ")
        )),
    }
}

const VIEWER: &str = include_str!("walkthrough_viewer.html");

fn photo_data(ctx: &Ctx, id: &str, max_w: u32, max_h: u32) -> Result<String> {
    let (_, bytes) = assets::bytes(ctx, id)?;
    let img = crate::media::decode(&bytes)?;
    // Re-encoding drops camera metadata (location, device) from the published page.
    let img = if img.width() > max_w || img.height() > max_h {
        img.resize(max_w, max_h, FilterType::Lanczos3)
    } else {
        img
    };
    let jpg = encode::jpeg(&img.to_rgba8(), 85)?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpg)))
}

/// The self-contained page: no network, no outside scripts, data in a JSON block.
pub fn web_page(ctx: &Ctx, w: &Walkthrough) -> Result<(String, Vec<String>)> {
    let ws = ctx.workspace()?.to_string();
    let mut notes = Vec::new();
    let mut rooms = Vec::new();
    let (mut staged, mut synthetic) = (false, false);
    let mut staged_rooms = Vec::new();
    for r in &w.rooms {
        let mut room_staged = false;
        let mut photos = Vec::new();
        for p in &r.photos {
            let url = photo_data(ctx, p, 2048, 2048)?;
            let a = ctx.read(|c| assets::get(c, &ws, p))?;
            room_staged |= a.provenance.virtually_staged;
            synthetic |= a.provenance.synthetic || a.provenance.origin == Origin::Generated;
            photos.push(json!({"src": url, "staged": a.provenance.virtually_staged, "generated": a.provenance.origin == Origin::Generated, "synthetic": a.provenance.synthetic, "credit": a.rights.attribution}));
        }
        let mut pano_info = None;
        let pano = match &r.panorama {
            Some(p) => {
                let a = ctx.read(|c| assets::get(c, &ws, p))?;
                if a.width.zip(a.height).is_some_and(|(x, y)| (x as f32 / y as f32 - 2.0).abs() > 0.1) {
                    notes.push(format!(
                        "The 360 photo for {} is not twice as wide as tall, so it will look stretched.",
                        r.name
                    ));
                }
                room_staged |= a.provenance.virtually_staged;
                synthetic |= a.provenance.synthetic || a.provenance.origin == Origin::Generated;
                pano_info = Some(json!({
                    "staged":a.provenance.virtually_staged, "generated":a.provenance.origin == Origin::Generated,
                    "synthetic":a.provenance.synthetic, "credit":a.rights.attribution
                }));
                Some(photo_data(ctx, p, 4096, 2048)?)
            }
            None => None,
        };
        if room_staged {
            staged_rooms.push(r.name.clone());
        }
        staged |= room_staged;
        rooms.push(json!({"id": r.id, "name": r.name, "note": r.note, "photos": photos, "panorama": pano, "panorama_info": pano_info, "hotspots": r.hotspots}));
    }
    let disclosure =
        w.disclosure.clone().filter(|line| !line.trim().is_empty()).or(match (staged, synthetic) {
            (true, _) => Some(format!(
                "{}. Furniture and decor in those photos were added digitally and are not included.",
                staged_note(&staged_rooms).unwrap_or_else(|| "Some photos are virtually staged".into())
            )),
            (false, true) => {
                Some("Some images were made with AI and may not show the property exactly.".into())
            }
            _ => None,
        });
    let data = json!({"property": w.property, "area": area_line(&w.property, w.area.as_deref()), "price": w.price, "details": w.details, "rooms": rooms, "disclosure": disclosure});
    // Only the fixed, self-contained module may run. Hash the exact inline text
    // with the line endings the HTML parser sees. Never substitute into user data.
    let (head, tail) = VIEWER.split_once("{{DATA}}").expect("viewer data");
    let tail = tail.replace("{{PANORAMA}}", include_str!("panorama.js")).replace("\r\n", "\n");
    let script = tail
        .split_once("<script type=\"module\">")
        .and_then(|(_, s)| s.split_once("</script>"))
        .expect("viewer module")
        .0;
    let digest = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(script.as_bytes()));
    let head = head.replace("{{HASH}}", &digest).replace("{{TITLE}}", &html_escape(&w.property));
    // Even a comment or script tag in a room name is plain text.
    let data = data.to_string().replace('<', "\\u003c");
    Ok((format!("{head}{data}{tail}"), notes))
}
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebExport {
    pub asset: assets::Asset,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WalkthroughExport {
    pub id: String,
    /// The approved version on screen when the person asked for a page.
    pub expected_version: Option<i64>,
}

fn approved(db: &Connection, ws: &str, id: &str, version: Option<i64>) -> Result<projects::Project> {
    let p = projects::get(db, ws, id)?;
    if p.kind != ProjectKind::Walkthrough {
        return Err(Error::invalid("That project is not a walkthrough."));
    }
    p.expect_version(version)?;
    if p.state != ProjectState::Approved {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Approve the walkthrough before publishing it as a page.",
        )
        .recovery("Submit it for review, then approve it."));
    }
    Ok(p)
}

/// A change of credit or staging can also make the rendered page out of date.
fn cleared_photos(
    db: &Connection,
    ws: &str,
    ids: &[String],
    now: Ms,
) -> Result<Vec<(String, Rights, Provenance)>> {
    let mut problems = Vec::new();
    let mut photos = Vec::new();
    for id in ids {
        let a = assets::get(db, ws, id)?;
        for p in rights::check(id, &a.rights, &a.provenance, Use::Web, now) {
            if p.blocking {
                problems.push(format!("{}: {}", a.name, p.message));
            }
        }
        photos.push((a.sha256, a.rights, a.provenance));
    }
    if !problems.is_empty() {
        return Err(Error::new(Code::Denied, "Some photos are not cleared for use on the web.")
            .recovery(problems.join(" "))
            .data(json!({"problems": problems})));
    }
    Ok(photos)
}

fn export(c: Ctx, i: WalkthroughExport) -> Result<WebExport> {
    let ws = c.workspace()?;
    let p = c.read(|db| approved(db, ws, &i.id, i.expected_version))?;
    let w = Walkthrough::parse(&p.body)?;
    let ids = w.asset_ids();
    let photos = c.read(|db| cleared_photos(db, ws, &ids, c.k.now()))?;
    let (html, notes) = web_page(&c, &w)?;
    // Stage the page outside the writer lock. A refused export leaves no page behind.
    let hash = store::sha256(html.as_bytes());
    let path = store::blob_path(&c.k, &hash)?;
    let mut staged = tempfile::NamedTempFile::new_in(store::root(&c.k)?)?;
    staged.write_all(html.as_bytes())?;
    let asset = c.write(|tx| {
        // Recheck even legacy calls: the tour may have changed or lost its approval during encoding.
        approved(tx, ws, &i.id, Some(p.version))?;
        if cleared_photos(tx, ws, &ids, tx.now)? != photos {
            return Err(Error::conflict("The project changed. Review the latest version first."));
        }
        let page = NewAsset {
            name: format!("{} walkthrough.html", w.property),
            mime: "text/html".into(),
            kind: Some(AssetKind::Document),
            tags: vec!["walkthrough".into(), "web".into()],
            rights: Rights { licence: Some("owned".into()), uses: vec![Use::Web], ..Default::default() },
            provenance: Provenance {
                origin: Origin::Rendered,
                project_id: Some(p.id),
                derived_from: ids,
                ..Default::default()
            },
            ..Default::default()
        };
        let (asset, _) = assets::record(tx, ws, &hash, html.len() as i64, page)?;
        // Existing projects can still render archived inputs. An identical *output*
        // must be live, or the download we are about to offer cannot work.
        if asset.state != assets::AssetState::Active {
            return Err(Error::conflict(
                "This file already exists in Content. Check the original asset and restore it if archived.",
            ));
        }
        std::fs::create_dir_all(path.parent().expect("blob dir"))?;
        if let Err(e) = staged.persist_noclobber(path)
            && e.error.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e.error.into());
        }
        Ok(asset)
    })?;
    Ok(WebExport { asset, notes })
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::write("content.walkthrough_export", "Make a walkthrough web page").describe(
            "Turn an approved walkthrough into one self-contained HTML file: photos per room, a 360-degree viewer for panoramas, hotspots between rooms and a disclosure when anything is virtually staged or generated. Every photo must be cleared for web use.",
        )
        .timeout(300),
        |c: Ctx, i: WalkthroughExport| async move {
            tokio::task::spawn_blocking(move || export(c, i)).await?
        },
    );
}

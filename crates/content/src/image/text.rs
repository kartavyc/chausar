//! Text with real shaping (harfrust, the maintained Rust port of HarfBuzz) so Devanagari conjuncts
//! and matras come out right; fonts read and drawn with skrifa. Font fallback per script, wrapping,
//! shrink-to-fit, boxes, outlines and shadows.

use chausar_kernel::{Error, Result};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::{FileRef, FontRef};
use skrifa::string::StringId;
use skrifa::{GlyphId, MetadataProvider};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::{FillRule, Paint, PathBuilder, PixmapMut, Stroke, Transform};

type FaceData = (Arc<Vec<u8>>, u32);

/// One face found on this computer: where it is and what it is called.
struct FaceInfo {
    path: PathBuf,
    index: u32,
    families: Vec<String>,
    weight: f32,
    italic: bool,
}

/// Installed fonts plus fonts from the library. Names are read once; font files are loaded when
/// first used and kept.
pub struct Fonts {
    faces: Vec<FaceInfo>,
    files: Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>,
    extra: Mutex<HashMap<String, FaceData>>,
}

static SYSTEM: OnceLock<Arc<Fonts>> = OnceLock::new();

/// Families tried, in order, for Devanagari when the chosen font has none.
const DEVANAGARI: &[&str] = &[
    "Noto Sans Devanagari",
    "Kohinoor Devanagari",
    "Mukta",
    "Devanagari Sangam MN",
    "ITF Devanagari",
    "Devanagari MT",
    "Lohit Devanagari",
    "Nirmala UI",
    "Mangal",
];
const LATIN: &[&str] = &[
    "Inter",
    "Noto Sans",
    "Helvetica Neue",
    "Helvetica",
    "Avenir Next",
    "Arial",
    "DejaVu Sans",
    "Liberation Sans",
];
const SERIF: &[&str] =
    &["Noto Serif", "Georgia", "Times New Roman", "Times", "DejaVu Serif", "Liberation Serif"];
const MONO: &[&str] =
    &["Noto Sans Mono", "Menlo", "SF Mono", "Courier New", "DejaVu Sans Mono", "Liberation Mono"];

fn font_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut d: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::var_os("CHAUSAR_FONTS_DIR") {
        d.push(dir.into());
    }
    if cfg!(target_os = "macos") {
        d.extend(["/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from));
        d.extend(home.iter().map(|h| h.join("Library/Fonts")));
    } else if cfg!(windows) {
        let windir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
        d.push(windir.join("Fonts"));
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            d.push(PathBuf::from(l).join("Microsoft\\Windows\\Fonts"));
        }
    } else {
        d.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
        d.extend(home.iter().flat_map(|h| [h.join(".local/share/fonts"), h.join(".fonts")]));
    }
    d
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: u8) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && depth < 6 {
            walk(&p, out, depth + 1);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| ["ttf", "otf", "ttc", "otc"].contains(&x.to_ascii_lowercase().as_str()))
        {
            out.push(p);
        }
    }
}

fn names(f: &FontRef) -> Vec<String> {
    let mut out = Vec::new();
    for id in [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME] {
        for s in f.localized_strings(id) {
            let n = s.to_string();
            if !n.is_empty() && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

fn describe(path: &Path, data: &[u8]) -> Vec<FaceInfo> {
    let fonts: Vec<(u32, FontRef)> = match FileRef::new(data) {
        Ok(FileRef::Font(f)) => vec![(0, f)],
        Ok(FileRef::Collection(c)) => (0..c.len()).filter_map(|i| c.get(i).ok().map(|f| (i, f))).collect(),
        Err(_) => vec![],
    };
    fonts
        .into_iter()
        .map(|(index, f)| {
            let a = f.attributes();
            FaceInfo {
                path: path.to_path_buf(),
                index,
                families: names(&f),
                weight: a.weight.value(),
                italic: a.style != skrifa::attribute::Style::Normal,
            }
        })
        .filter(|f| !f.families.is_empty())
        .collect()
}

fn font_ref(d: &FaceData) -> Option<FontRef<'_>> {
    FontRef::from_index(&d.0, d.1).ok()
}
fn glyph_of(d: &FaceData, c: char) -> Option<GlyphId> {
    font_ref(d)?.charmap().map(c)
}

impl Fonts {
    pub fn system() -> Arc<Fonts> {
        SYSTEM
            .get_or_init(|| {
                let mut files = Vec::new();
                for d in font_dirs() {
                    walk(&d, &mut files, 0);
                }
                let faces = files
                    .iter()
                    .filter_map(|p| std::fs::read(p).ok().map(|b| describe(p, &b)))
                    .flatten()
                    .collect();
                Arc::new(Fonts { faces, files: Mutex::default(), extra: Mutex::default() })
            })
            .clone()
    }
    /// Make a font file from the library available under `key` (its asset id).
    pub fn add(&self, key: &str, bytes: Vec<u8>) -> Result<()> {
        FontRef::from_index(&bytes, 0).map_err(|_| Error::invalid("That font file cannot be read."))?;
        self.extra.lock().expect("fonts").insert(key.into(), (Arc::new(bytes), 0));
        Ok(())
    }
    fn load(&self, f: &FaceInfo) -> Option<FaceData> {
        let mut files = self.files.lock().ok()?;
        let bytes = match files.get(&f.path) {
            Some(b) => b.clone(),
            None => {
                let b = Arc::new(std::fs::read(&f.path).ok()?);
                files.insert(f.path.clone(), b.clone());
                b
            }
        };
        Some((bytes, f.index))
    }
    fn query(&self, family: &str, weight: u16) -> Option<FaceData> {
        let list: &[&str] = match family.to_ascii_lowercase().as_str() {
            "sans-serif" | "sans" => LATIN,
            "serif" => SERIF,
            "monospace" => MONO,
            _ => &[],
        };
        if !list.is_empty() {
            return list.iter().find_map(|f| self.query(f, weight));
        }
        let w = weight as f32;
        self.faces
            .iter()
            .filter(|f| f.families.iter().any(|n| n.eq_ignore_ascii_case(family)))
            .min_by(|a, b| {
                let score = |f: &FaceInfo| (f.weight - w).abs() + if f.italic { 1000.0 } else { 0.0 };
                score(a).total_cmp(&score(b))
            })
            .and_then(|f| self.load(f))
    }
    /// The face for a family name or library font key, falling back to a common sans.
    fn primary(&self, family: Option<&str>, weight: u16) -> Result<FaceData> {
        if let Some(f) = family {
            if let Some(d) = self.extra.lock().expect("fonts").get(f) {
                return Ok(d.clone());
            }
            if let Some(d) = self.query(f, weight) {
                return Ok(d);
            }
        }
        LATIN
            .iter()
            .find_map(|f| self.query(f, weight))
            .or_else(|| self.faces.iter().find(|f| !f.italic).and_then(|f| self.load(f)))
            .ok_or_else(|| {
                Error::missing("fonts", "No fonts are installed on this computer.")
                    .recovery("Add a font file to the library and use it in the brand kit.")
            })
    }
    fn covering(&self, c: char, weight: u16) -> Option<FaceData> {
        if is_devanagari(c)
            && let Some(d) = DEVANAGARI.iter().find_map(|f| self.query(f, weight))
        {
            return Some(d);
        }
        self.faces
            .iter()
            .filter(|f| !f.italic)
            .filter_map(|f| self.load(f))
            .find(|d| glyph_of(d, c).is_some())
    }
}

fn is_devanagari(c: char) -> bool {
    matches!(c as u32, 0x0900..=0x097F | 0xA8E0..=0xA8FF | 0x1CD0..=0x1CFF)
}
/// Characters that belong with whatever came before (joiners, marks, spaces).
fn sticky(c: char) -> bool {
    matches!(c as u32, 0x200C | 0x200D | 0x0300..=0x036F | 0x0951..=0x0954) || c.is_whitespace()
}

/// A run of text drawn with one face.
struct Run {
    face: FaceData,
    text: String,
}

pub struct Layout<'a> {
    fonts: &'a Fonts,
    primary: FaceData,
    weight: u16,
    fallbacks: HashMap<bool, Option<FaceData>>,
}
impl<'a> Layout<'a> {
    pub fn new(fonts: &'a Fonts, family: Option<&str>, weight: u16) -> Result<Self> {
        Ok(Layout { fonts, primary: fonts.primary(family, weight)?, weight, fallbacks: HashMap::new() })
    }
    fn has(face: &FaceData, c: char) -> bool {
        glyph_of(face, c).is_some()
    }
    fn runs(&mut self, text: &str) -> Vec<Run> {
        let mut out: Vec<Run> = Vec::new();
        for c in text.chars() {
            let face = if sticky(c) && !out.is_empty() {
                None
            } else if Self::has(&self.primary, c) {
                Some(self.primary.clone())
            } else {
                let key = is_devanagari(c);
                let (fonts, weight) = (self.fonts, self.weight);
                let fb = self.fallbacks.entry(key).or_insert_with(|| fonts.covering(c, weight)).clone();
                Some(fb.unwrap_or_else(|| self.primary.clone()))
            };
            match (face, out.last_mut()) {
                (None, Some(last)) => last.text.push(c),
                (Some(f), Some(last)) if Arc::ptr_eq(&f.0, &last.face.0) && f.1 == last.face.1 => {
                    last.text.push(c)
                }
                (Some(f), _) => out.push(Run { face: f, text: c.to_string() }),
                (None, None) => out.push(Run { face: self.primary.clone(), text: c.to_string() }),
            }
        }
        out
    }
    /// Width of one line at `size` pixels.
    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        self.runs(text).iter().map(|r| shape(r, size).map(|g| g.advance).unwrap_or(0.0)).sum()
    }
    /// Ascent and descent of the primary face at `size`.
    pub fn metrics(&self, size: f32) -> (f32, f32) {
        match font_ref(&self.primary) {
            Some(f) => {
                let m = f.metrics(Size::new(size), LocationRef::default());
                (m.ascent, -m.descent)
            }
            None => (size * 0.8, size * 0.2),
        }
    }
    /// Greedy word wrap to `width`, keeping explicit line breaks.
    pub fn wrap(&mut self, text: &str, size: f32, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for para in text.split('\n') {
            let mut line = String::new();
            for word in para.split(' ') {
                let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if !line.is_empty() && self.measure(&candidate, size) > width {
                    lines.push(std::mem::take(&mut line));
                    line = word.to_string();
                } else {
                    line = candidate;
                }
            }
            lines.push(line);
        }
        lines
    }
    /// Draw one line with its left end at `x` and baseline at `y`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_line(
        &mut self,
        pix: &mut PixmapMut,
        text: &str,
        size: f32,
        x: f32,
        y: f32,
        paint: &Paint,
        stroke: Option<(&Paint, f32)>,
    ) {
        let mut pen = x;
        for run in self.runs(text) {
            let Some(shaped) = shape(&run, size) else { continue };
            if let Some(path) = shaped.path(&run, pen, y) {
                if let Some((sp, w)) = stroke {
                    let st = Stroke { width: w, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                    pix.stroke_path(&path, sp, &st, Transform::identity(), None);
                }
                pix.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
            }
            pen += shaped.advance;
        }
    }
}

struct Shaped {
    glyphs: Vec<(u32, f32, f32)>,
    advance: f32,
    size: f32,
}
fn shape(run: &Run, size: f32) -> Option<Shaped> {
    let blob: Arc<dyn AsRef<[u8]> + Send + Sync> = run.face.0.clone();
    let font = harfrust::Font::new(blob, run.face.1)?;
    let scale = size / font.units_per_em() as f32;
    let shaper = harfrust::ShaperFont::new(&font);
    let mut buf = harfrust::Buffer::new();
    buf.push_str(&run.text);
    buf.guess_segment_properties();
    harfrust::shape(&shaper, &mut buf, harfrust::ShapeOptions::default()).ok()?;
    let mut pen = 0.0;
    let mut glyphs = Vec::with_capacity(buf.len());
    for (info, pos) in buf.glyph_infos().iter().zip(buf.glyph_positions()) {
        glyphs.push((info.glyph_id, pen + pos.x_offset as f32 * scale, pos.y_offset as f32 * scale));
        pen += pos.x_advance as f32 * scale;
    }
    Some(Shaped { glyphs, advance: pen, size })
}
impl Shaped {
    fn path(&self, run: &Run, x: f32, baseline: f32) -> Option<tiny_skia::Path> {
        let font = font_ref(&run.face)?;
        let outlines = font.outline_glyphs();
        let mut pb = PathBuilder::new();
        for &(gid, gx, gy) in &self.glyphs {
            let Some(g) = outlines.get(GlyphId::new(gid)) else { continue };
            let mut pen = Outline { pb: &mut pb, x: x + gx, y: baseline - gy };
            let _ = g.draw(DrawSettings::unhinted(Size::new(self.size), LocationRef::default()), &mut pen);
        }
        pb.finish()
    }
}

/// Receives glyph outlines already scaled to pixels, y up, and places them on the canvas.
struct Outline<'a> {
    pb: &'a mut PathBuilder,
    x: f32,
    y: f32,
}
impl Outline<'_> {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x, self.y - y)
    }
}
impl OutlinePen for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (a, b) = self.p(x, y);
        self.pb.move_to(a, b);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (a, b) = self.p(x, y);
        self.pb.line_to(a, b);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b) = self.p(x1, y1);
        let (c, d) = self.p(x, y);
        self.pb.quad_to(a, b, c, d);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b) = self.p(x1, y1);
        let (c, d) = self.p(x2, y2);
        let (e, f) = self.p(x, y);
        self.pb.cubic_to(a, b, c, d, e, f);
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devanagari_shapes_into_fewer_glyphs_than_characters() {
        let fonts = Fonts::system();
        let mut l = match Layout::new(&fonts, None, 400) {
            Ok(l) => l,
            Err(_) => return, // no fonts on this machine
        };
        // "क्षत्रिय": conjuncts mean the shaper emits fewer glyphs than code points.
        let text = "क्षत्रिय";
        let runs = l.runs(text);
        assert_eq!(runs.len(), 1, "one face covers the whole word");
        if !Layout::has(&runs[0].face, 'क') {
            return; // no Devanagari font installed
        }
        let shaped = shape(&runs[0], 40.0).expect("shapes");
        assert!(shaped.glyphs.len() < text.chars().count(), "{} glyphs", shaped.glyphs.len());
        assert!(shaped.advance > 0.0);
    }

    #[test]
    fn wraps_to_width() {
        let fonts = Fonts::system();
        let Ok(mut l) = Layout::new(&fonts, None, 400) else { return };
        let lines = l.wrap("Sunlit two bedroom flat near the station", 40.0, 300.0);
        assert!(lines.len() >= 2);
        for line in &lines {
            assert!(l.measure(line, 40.0) <= 300.0 || !line.contains(' '));
        }
    }
}

//! Export presets for the places work ends up. Sizes follow each platform's published guidance;
//! limits change, so each preset says what it assumes.

use chausar_kernel::{Ctx, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Preset {
    pub id: &'static str,
    pub title: &'static str,
    pub platform: &'static str,
    pub width: u32,
    pub height: u32,
    /// `image`, `video` or `both`.
    pub media: &'static str,
    /// Default picture format: png, jpeg, webp or pdf.
    pub image_format: &'static str,
    pub dpi: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    /// Longest video the platform takes in this placement, in seconds (0 = no practical limit).
    pub max_seconds: u32,
    pub note: &'static str,
}

#[allow(clippy::too_many_arguments)]
const fn p(
    id: &'static str,
    title: &'static str,
    platform: &'static str,
    width: u32,
    height: u32,
    media: &'static str,
    image_format: &'static str,
    max_seconds: u32,
    note: &'static str,
) -> Preset {
    let big = width * height > 2_100_000;
    Preset {
        id,
        title,
        platform,
        width,
        height,
        media,
        image_format,
        dpi: 72,
        fps: 30,
        video_kbps: if big { 10_000 } else { 6_000 },
        audio_kbps: 160,
        max_seconds,
        note,
    }
}

pub const PRESETS: &[Preset] = &[
    p(
        "instagram_square",
        "Instagram square post",
        "instagram",
        1080,
        1080,
        "both",
        "jpeg",
        60,
        "Feed posts and carousels.",
    ),
    p(
        "instagram_portrait",
        "Instagram portrait post",
        "instagram",
        1080,
        1350,
        "both",
        "jpeg",
        60,
        "Takes the most space in the feed.",
    ),
    p(
        "instagram_story",
        "Instagram story or reel",
        "instagram",
        1080,
        1920,
        "both",
        "jpeg",
        90,
        "Keep text out of the top 250 and bottom 340 pixels.",
    ),
    p("youtube", "YouTube video", "youtube", 1920, 1080, "video", "jpeg", 0, "Full HD, 16:9."),
    p(
        "youtube_shorts",
        "YouTube Short",
        "youtube",
        1080,
        1920,
        "video",
        "jpeg",
        180,
        "Vertical, up to three minutes.",
    ),
    p(
        "youtube_thumbnail",
        "YouTube thumbnail",
        "youtube",
        1280,
        720,
        "image",
        "jpeg",
        0,
        "Under 2 MB; large readable text.",
    ),
    p(
        "whatsapp_status",
        "WhatsApp status",
        "whatsapp",
        1080,
        1920,
        "both",
        "jpeg",
        60,
        "Status videos are cut at 60 seconds.",
    ),
    p(
        "whatsapp_square",
        "WhatsApp image",
        "whatsapp",
        1080,
        1080,
        "image",
        "jpeg",
        0,
        "WhatsApp recompresses; keep text large.",
    ),
    p(
        "linkedin_landscape",
        "LinkedIn post",
        "linkedin",
        1200,
        627,
        "image",
        "jpeg",
        0,
        "Also the size of link previews.",
    ),
    p(
        "linkedin_square",
        "LinkedIn square post",
        "linkedin",
        1200,
        1200,
        "both",
        "jpeg",
        600,
        "Square works well in the feed.",
    ),
    p(
        "linkedin_video",
        "LinkedIn video",
        "linkedin",
        1920,
        1080,
        "video",
        "jpeg",
        600,
        "Up to ten minutes in a post.",
    ),
    p(
        "web_hero",
        "Website banner",
        "web",
        1920,
        1080,
        "both",
        "webp",
        0,
        "Lossless WebP; convert to smaller files on the site if needed.",
    ),
    p(
        "web_card",
        "Link preview card",
        "web",
        1200,
        630,
        "image",
        "png",
        0,
        "Open Graph image for shared links.",
    ),
    Preset {
        dpi: 300,
        ..p(
            "print_a4",
            "A4 print",
            "print",
            2480,
            3508,
            "image",
            "pdf",
            0,
            "A4 portrait at 300 dots per inch, no bleed.",
        )
    },
    Preset {
        dpi: 300,
        ..p(
            "print_a5",
            "A5 flyer",
            "print",
            1748,
            2480,
            "image",
            "pdf",
            0,
            "A5 portrait at 300 dots per inch, no bleed.",
        )
    },
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// Presets with this shape (width:height), for making aspect-ratio variants.
pub fn aspect(w: u32, h: u32) -> String {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let g = gcd(w, h).max(1);
    format!("{}:{}", w / g, h / g)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("content.presets", "List export presets").describe(
            "Sizes and settings for Instagram, YouTube, WhatsApp, LinkedIn, the web and print. Use a preset id wherever a format or size is asked for.",
        ),
        |_c: Ctx, _: chausar_kernel::Empty| async move { Result::Ok(PRESETS.to_vec()) },
    );
}

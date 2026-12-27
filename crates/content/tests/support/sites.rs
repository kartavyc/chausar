//! An invented Pune broker with three listings, for the website tests and the pictures of them.
#![allow(dead_code)]

use crate::support::import;
use chausar_kernel::Ctx;
use serde_json::{Value, json};

pub struct Pics {
    pub living: String,
    pub kitchen: String,
    pub exterior: String,
    pub bedroom: String,
    pub plan: String,
}

pub async fn pictures(c: &Ctx) -> Pics {
    let web = json!({"rights": {"licence": "owned", "owner": "Sahyadri Realty", "uses": ["web", "social"]}});
    let mut ids = vec![];
    for (n, scene) in [
        ("Living.jpg", Scene::Living),
        ("Kitchen.jpg", Scene::Kitchen),
        ("Exterior.jpg", Scene::Exterior),
        ("Bedroom.jpg", Scene::Bedroom),
        ("Plan.jpg", Scene::Plan),
    ] {
        ids.push(import(c, n, &draw(scene), web.clone()).await["asset"]["id"].as_str().unwrap().to_string());
    }
    Pics {
        living: ids[0].clone(),
        kitchen: ids[1].clone(),
        exterior: ids[2].clone(),
        bedroom: ids[3].clone(),
        plan: ids[4].clone(),
    }
}

pub fn reg(n: &str) -> Value {
    json!({"number": n, "authority": "MahaRERA", "website": "https://maharera.maharashtra.gov.in", "checked_on": "2026-12-10"})
}

pub fn body(p: Option<&Pics>, style: &str) -> Value {
    let ph = |id: Option<&String>, room: &str| {
        id.map(|i| json!([{"asset_id": i, "room": room}])).unwrap_or(json!([]))
    };
    let mut two = ph(p.map(|p| &p.living), "living_room");
    if let (Some(a), Some(p)) = (two.as_array_mut(), p) {
        a.push(json!({"asset_id": p.kitchen, "room": "kitchen"}));
        a.push(json!({"asset_id": p.bedroom, "room": "bedroom"}));
    }
    // The owner's own photos as a walk: in at the living room, then the kitchen and the bedroom.
    let tour = p
        .map(|p| {
            json!([
                {"id": "living", "room": "living_room", "name": "Living and dining", "photo": p.living,
                 "doors": [{"to": "kitchen", "at": {"x": 78.0, "y": 52.0}}, {"to": "bedroom", "at": {"x": 22.0, "y": 50.0}}],
                 "on_plan": {"x": 35.0, "y": 60.0}},
                {"id": "kitchen", "room": "kitchen", "photo": p.kitchen,
                 "doors": [{"to": "living", "at": {"x": 15.0, "y": 55.0}}], "on_plan": {"x": 75.0, "y": 30.0}},
                {"id": "bedroom", "room": "bedroom", "name": "Master bedroom", "photo": p.bedroom,
                 "doors": [{"to": "living", "at": {"x": 85.0, "y": 55.0}}], "on_plan": {"x": 25.0, "y": 25.0}}
            ])
        })
        .unwrap_or(json!([]));
    json!({
        "business": {
            "name": "Sahyadri Realty",
            "phone": "+91 90000 12345",
            "whatsapp": "+91 90000 12345",
            "email": "hello@sahyadri-realty.test",
            "office": "Baner Road, Pune",
            "city": "Pune",
            "state": "Maharashtra",
            "agent_registration": reg("A52100000417")
        },
        "languages": ["en", "hi"],
        "design": {"style": style, "brand": "#1F5C4A"},
        "home": ["hero", "featured", "about", "claims", "contact"],
        "listings": [
            {"id": "baner-2bhk", "project": "Green Orchard", "kind": "apartment", "configuration": "2 BHK", "carpet_sqft": 742,
             "price": {"minor": 985_000_000i64, "currency": "INR"}, "locality": "Baner", "city": "Pune", "status": "under_construction",
             "possession": "2027-06", "registration": reg("P52100047731"), "registration_required": true,
             "photos": two, "floor_plan": p.map(|p| p.plan.clone()), "amenities": ["lift", "parking", "power_backup", "gym", "children_play"], "featured": true, "tour": tour},
            {"id": "wakad-3bhk", "project": "Riverstone Heights", "kind": "apartment", "configuration": "3 BHK", "carpet_sqft": 1065,
             "price": {"minor": 1_420_000_000i64, "currency": "INR"}, "locality": "Wakad", "city": "Pune", "status": "ready",
             "registration": reg("P52100039950"), "registration_required": true,
             "photos": ph(p.map(|p| &p.exterior), "exterior"), "amenities": ["lift", "parking", "security", "pool", "club_house"], "featured": true},
            {"id": "hinjewadi-1bhk", "project": "Tech Park Residency", "kind": "apartment", "configuration": "1 BHK", "carpet_sqft": 455,
             "price": {"minor": 460_000_000i64, "currency": "INR"}, "locality": "Hinjewadi", "city": "Pune", "status": "new_launch",
             "registration_required": true, "amenities": ["lift", "parking"]}
        ],
        "claims": [
            {"id": "anita", "kind": "testimonial", "source": {"type": "business.note", "id": "note_feedback_17", "title": "Feedback form, August"}, "by": "Anita, Wakad"}
        ],
        "form": {"mode": "chausar", "asks": ["budget", "timeline", "loan", "visit"],
                 "budget_bands": [{"minor": 600_000_000i64, "currency": "INR"}, {"minor": 1_000_000_000i64, "currency": "INR"}, {"minor": 1_500_000_000i64, "currency": "INR"}]},
        "domain": "www.sahyadri-realty.test"
    })
}

pub fn texts() -> Value {
    json!([
        {"key": "home.headline", "lang": "en", "text": "Homes in west Pune, with every registration shown"},
        {"key": "home.headline", "lang": "hi", "text": "पश्चिम पुणे में घर, हर रजिस्ट्रेशन के साथ"},
        {"key": "home.intro", "lang": "en", "text": "We help families buy flats in Baner, Wakad and Hinjewadi. Every listing shows its RERA number, carpet area and price, so you can check before you visit."},
        {"key": "home.intro", "lang": "hi", "text": "हम बाणेर, वाकड और हिंजवडी में परिवारों को फ़्लैट खरीदने में मदद करते हैं। हर लिस्टिंग पर RERA नंबर, कार्पेट एरिया और कीमत लिखी है, ताकि आप देखने आने से पहले जाँच सकें।"},
        {"key": "about.body", "lang": "en", "text": "Sahyadri Realty is a small team on Baner Road. We work with a handful of developers we know, and we will tell you what we know and what we do not.\n\nVisits are on weekdays and Saturdays; call or send a WhatsApp message to fix a time."},
        {"key": "about.body", "lang": "hi", "text": "सह्याद्री रियल्टी बाणेर रोड पर एक छोटी टीम है। हम कुछ ही डेवलपर्स के साथ काम करते हैं जिन्हें हम जानते हैं, और जो हमें पता है और जो नहीं, दोनों साफ़ बताएँगे।\n\nसाइट विज़िट सोमवार से शनिवार होती हैं; समय तय करने के लिए कॉल या WhatsApp करें।"},
        {"key": "claim.anita", "lang": "en", "text": "They showed us the RERA page for the project before we paid anything, and answered every call."},
        {"key": "claim.anita", "lang": "hi", "text": "पैसे देने से पहले उन्होंने हमें प्रोजेक्ट का RERA पेज दिखाया, और हर कॉल का जवाब दिया।"},
        {"key": "listing.baner-2bhk.description", "lang": "en", "text": "A 2 BHK on the ninth floor facing the hills, with a separate utility area. Possession is planned for June 2027 as registered."},
        {"key": "listing.baner-2bhk.description", "lang": "hi", "text": "नौवीं मंज़िल पर पहाड़ियों की तरफ़ 2 BHK, अलग यूटिलिटी एरिया के साथ। रजिस्ट्रेशन के अनुसार पज़ेशन जून 2027 में तय है।"}
    ])
}

#[derive(Clone, Copy, PartialEq)]
pub enum Scene {
    Exterior,
    Living,
    Kitchen,
    Bedroom,
    Plan,
}

/// A picture drawn by code: simple shapes, soft light, no text. Invented, owned by nobody else.
pub fn draw(scene: Scene) -> Vec<u8> {
    use tiny_skia::{
        Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect, SpreadMode,
        Stroke, Transform,
    };
    let (w, h) = (1800.0f32, 1200.0f32);
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let rgb = |r: u8, g: u8, b: u8| Color::from_rgba8(r, g, b, 255);
    let solid = |c: Color| {
        let mut p = Paint::default();
        p.set_color(c);
        p.anti_alias = true;
        p
    };
    let grad = |x0: f32, y0: f32, x1: f32, y1: f32, a: Color, b: Color| {
        let shader = LinearGradient::new(
            Point::from_xy(x0, y0),
            Point::from_xy(x1, y1),
            vec![GradientStop::new(0.0, a), GradientStop::new(1.0, b)],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        Paint { shader, anti_alias: true, ..Default::default() }
    };
    let id = Transform::identity();
    let rect = |pm: &mut Pixmap, x: f32, y: f32, ww: f32, hh: f32, p: &Paint| {
        if let Some(r) = Rect::from_xywh(x, y, ww, hh) {
            pm.fill_rect(r, p, id, None);
        }
    };
    let round = |pm: &mut Pixmap, x: f32, y: f32, ww: f32, hh: f32, r: f32, p: &Paint| {
        let mut b = PathBuilder::new();
        b.move_to(x + r, y);
        b.line_to(x + ww - r, y);
        b.quad_to(x + ww, y, x + ww, y + r);
        b.line_to(x + ww, y + hh - r);
        b.quad_to(x + ww, y + hh, x + ww - r, y + hh);
        b.line_to(x + r, y + hh);
        b.quad_to(x, y + hh, x, y + hh - r);
        b.line_to(x, y + r);
        b.quad_to(x, y, x + r, y);
        b.close();
        pm.fill_path(&b.finish().unwrap(), p, FillRule::Winding, id, None);
    };
    let circle = |pm: &mut Pixmap, x: f32, y: f32, r: f32, p: &Paint| {
        pm.fill_path(&PathBuilder::from_circle(x, y, r).unwrap(), p, FillRule::Winding, id, None);
    };
    // The same small hash every time, so pictures are stable from build to build.
    let noise = |i: u32| ((i.wrapping_mul(2_654_435_761) >> 13) % 1000) as f32 / 1000.0;
    let hills = |pm: &mut Pixmap, x0: f32, x1: f32, base: f32, c: Color| {
        let mut b = PathBuilder::new();
        b.move_to(x0, base);
        let n = 9;
        for i in 0..=n {
            let x = x0 + (x1 - x0) * i as f32 / n as f32;
            let y = base - 60.0 - 70.0 * noise(i + 7);
            b.quad_to(x - (x1 - x0) / n as f32 / 2.0, y - 30.0, x, y);
        }
        b.line_to(x1, base + 400.0);
        b.line_to(x0, base + 400.0);
        b.close();
        pm.fill_path(&b.finish().unwrap(), &solid(c), FillRule::Winding, id, None);
    };
    match scene {
        Scene::Exterior => {
            rect(
                &mut pm,
                0.0,
                0.0,
                w,
                h,
                &grad(0.0, 0.0, 0.0, 800.0, rgb(126, 168, 214), rgb(244, 214, 176)),
            );
            hills(&mut pm, 0.0, w, 760.0, rgb(150, 160, 150));
            hills(&mut pm, -200.0, w + 200.0, 860.0, rgb(118, 136, 112));
            // The tower, lit from the left.
            rect(
                &mut pm,
                640.0,
                170.0,
                560.0,
                830.0,
                &grad(640.0, 0.0, 1200.0, 0.0, rgb(238, 232, 222), rgb(196, 188, 176)),
            );
            rect(&mut pm, 640.0, 150.0, 560.0, 26.0, &solid(rgb(120, 112, 104)));
            for floor in 0..12 {
                let y = 200.0 + floor as f32 * 66.0;
                for col in 0..5 {
                    let x = 668.0 + col as f32 * 106.0;
                    let lit = noise(floor * 7 + col) > 0.72;
                    rect(
                        &mut pm,
                        x,
                        y,
                        78.0,
                        40.0,
                        &solid(if lit { rgb(250, 214, 150) } else { rgb(96, 116, 136) }),
                    );
                }
                rect(&mut pm, 650.0, y + 44.0, 540.0, 8.0, &solid(rgb(170, 160, 150)));
            }
            rect(
                &mut pm,
                1200.0,
                330.0,
                300.0,
                670.0,
                &grad(1200.0, 0.0, 1500.0, 0.0, rgb(214, 206, 194), rgb(180, 172, 160)),
            );
            for floor in 0..10 {
                for col in 0..3 {
                    rect(
                        &mut pm,
                        1224.0 + col as f32 * 92.0,
                        360.0 + floor as f32 * 62.0,
                        64.0,
                        34.0,
                        &solid(rgb(104, 122, 140)),
                    );
                }
            }
            rect(
                &mut pm,
                0.0,
                990.0,
                w,
                210.0,
                &grad(0.0, 990.0, 0.0, 1200.0, rgb(104, 120, 92), rgb(78, 92, 70)),
            );
            rect(&mut pm, 0.0, 1080.0, w, 120.0, &solid(rgb(92, 92, 96)));
            for i in 0..14 {
                let x = 40.0 + i as f32 * 130.0 + 40.0 * noise(i);
                rect(&mut pm, x - 6.0, 930.0, 12.0, 70.0, &solid(rgb(92, 70, 52)));
                circle(
                    &mut pm,
                    x,
                    900.0,
                    58.0 + 20.0 * noise(i + 3),
                    &solid(rgb(70 + (30.0 * noise(i + 9)) as u8, 112, 72)),
                );
            }
        }
        Scene::Living | Scene::Bedroom | Scene::Kitchen => {
            let wall = match scene {
                Scene::Living => rgb(236, 228, 214),
                Scene::Bedroom => rgb(222, 226, 228),
                _ => rgb(240, 238, 232),
            };
            rect(&mut pm, 0.0, 0.0, w, h, &grad(0.0, 0.0, w, 0.0, wall, rgb(200, 192, 180)));
            // A big window with the hills outside.
            let (wx, wy, ww, wh) = (980.0, 150.0, 620.0, 560.0);
            rect(&mut pm, wx - 18.0, wy - 18.0, ww + 36.0, wh + 36.0, &solid(rgb(250, 250, 248)));
            rect(
                &mut pm,
                wx,
                wy,
                ww,
                wh,
                &grad(0.0, wy, 0.0, wy + wh, rgb(150, 190, 226), rgb(236, 226, 206)),
            );
            hills(&mut pm, wx, wx + ww, wy + wh - 80.0, rgb(140, 156, 140));
            rect(&mut pm, wx + ww / 2.0 - 6.0, wy, 12.0, wh, &solid(rgb(250, 250, 248)));
            // Floor.
            rect(
                &mut pm,
                0.0,
                860.0,
                w,
                340.0,
                &grad(0.0, 860.0, 0.0, 1200.0, rgb(190, 150, 112), rgb(150, 110, 78)),
            );
            for i in 0..16 {
                rect(
                    &mut pm,
                    i as f32 * 120.0 + 60.0 * (i % 2) as f32,
                    860.0,
                    3.0,
                    340.0,
                    &solid(rgb(140, 104, 74)),
                );
            }
            // Light from the window on the floor.
            let mut glow = PathBuilder::new();
            glow.move_to(wx, 860.0);
            glow.line_to(wx + ww, 860.0);
            glow.line_to(wx + ww - 200.0, 1200.0);
            glow.line_to(wx - 420.0, 1200.0);
            glow.close();
            pm.fill_path(
                &glow.finish().unwrap(),
                &solid(Color::from_rgba8(255, 240, 210, 60)),
                FillRule::Winding,
                id,
                None,
            );
            match scene {
                Scene::Living => {
                    round(&mut pm, 180.0, 960.0, 700.0, 120.0, 30.0, &solid(rgb(204, 196, 186)));
                    round(&mut pm, 160.0, 700.0, 740.0, 300.0, 40.0, &solid(rgb(82, 104, 118)));
                    round(&mut pm, 200.0, 620.0, 660.0, 200.0, 40.0, &solid(rgb(96, 120, 134)));
                    for i in 0..3 {
                        round(
                            &mut pm,
                            230.0 + i as f32 * 210.0,
                            760.0,
                            190.0,
                            150.0,
                            30.0,
                            &solid(rgb(110, 134, 148)),
                        );
                    }
                    round(&mut pm, 280.0, 640.0, 120.0, 110.0, 24.0, &solid(rgb(214, 160, 90)));
                    circle(&mut pm, 1660.0, 800.0, 90.0, &solid(rgb(84, 128, 84)));
                    rect(&mut pm, 1630.0, 860.0, 60.0, 90.0, &solid(rgb(170, 120, 84)));
                    rect(&mut pm, 120.0, 200.0, 380.0, 260.0, &solid(rgb(248, 246, 240)));
                    rect(
                        &mut pm,
                        140.0,
                        220.0,
                        340.0,
                        220.0,
                        &grad(140.0, 220.0, 480.0, 440.0, rgb(214, 168, 120), rgb(120, 140, 150)),
                    );
                }
                Scene::Bedroom => {
                    round(&mut pm, 180.0, 480.0, 640.0, 260.0, 24.0, &solid(rgb(150, 112, 86)));
                    round(&mut pm, 140.0, 720.0, 720.0, 280.0, 30.0, &solid(rgb(246, 244, 238)));
                    round(&mut pm, 140.0, 820.0, 720.0, 180.0, 30.0, &solid(rgb(120, 146, 160)));
                    round(&mut pm, 220.0, 650.0, 240.0, 110.0, 30.0, &solid(rgb(250, 250, 246)));
                    round(&mut pm, 520.0, 650.0, 240.0, 110.0, 30.0, &solid(rgb(250, 250, 246)));
                    rect(&mut pm, 900.0, 760.0, 130.0, 140.0, &solid(rgb(170, 128, 92)));
                    circle(&mut pm, 965.0, 690.0, 50.0, &solid(rgb(250, 226, 170)));
                }
                _ => {
                    rect(&mut pm, 0.0, 640.0, 960.0, 260.0, &solid(rgb(70, 86, 98)));
                    rect(&mut pm, 0.0, 620.0, 980.0, 30.0, &solid(rgb(228, 224, 216)));
                    for i in 0..5 {
                        rect(&mut pm, 20.0 + i as f32 * 190.0, 670.0, 170.0, 210.0, &solid(rgb(82, 98, 110)));
                        rect(&mut pm, 90.0 + i as f32 * 190.0, 690.0, 30.0, 6.0, &solid(rgb(200, 200, 196)));
                    }
                    for i in 0..4 {
                        rect(
                            &mut pm,
                            30.0 + i as f32 * 230.0,
                            140.0,
                            210.0,
                            280.0,
                            &solid(rgb(246, 244, 238)),
                        );
                    }
                    round(&mut pm, 320.0, 520.0, 120.0, 100.0, 20.0, &solid(rgb(180, 70, 56)));
                    circle(&mut pm, 700.0, 590.0, 34.0, &solid(rgb(230, 200, 80)));
                }
            }
        }
        Scene::Plan => {
            rect(&mut pm, 0.0, 0.0, w, h, &solid(rgb(252, 252, 250)));
            let ink = solid(rgb(40, 44, 48));
            let line = |pm: &mut Pixmap, pts: &[(f32, f32)], width: f32| {
                let mut b = PathBuilder::new();
                b.move_to(pts[0].0, pts[0].1);
                for p in &pts[1..] {
                    b.line_to(p.0, p.1);
                }
                let st = Stroke { width, ..Stroke::default() };
                pm.stroke_path(&b.finish().unwrap(), &ink, &st, id, None);
            };
            line(
                &mut pm,
                &[(200.0, 150.0), (1600.0, 150.0), (1600.0, 1050.0), (200.0, 1050.0), (200.0, 150.0)],
                18.0,
            );
            line(&mut pm, &[(850.0, 150.0), (850.0, 520.0)], 10.0);
            line(&mut pm, &[(850.0, 640.0), (850.0, 1050.0)], 10.0);
            line(&mut pm, &[(200.0, 600.0), (700.0, 600.0)], 10.0);
            line(&mut pm, &[(1200.0, 150.0), (1200.0, 560.0), (1600.0, 560.0)], 10.0);
            line(&mut pm, &[(1200.0, 760.0), (1600.0, 760.0)], 10.0);
            for (x, y, ww, hh) in [
                (260.0, 200.0, 520.0, 330.0),
                (260.0, 660.0, 520.0, 330.0),
                (900.0, 600.0, 260.0, 400.0),
                (1250.0, 200.0, 300.0, 300.0),
                (1250.0, 800.0, 300.0, 200.0),
            ] {
                rect(&mut pm, x, y, ww, hh, &solid(rgb(238, 240, 236)));
            }
            for (x, y) in [(700.0, 600.0), (850.0, 520.0), (1200.0, 560.0)] {
                let mut b = PathBuilder::new();
                b.move_to(x, y);
                b.quad_to(x + 110.0, y, x + 110.0, y + 110.0);
                pm.stroke_path(
                    &b.finish().unwrap(),
                    &solid(rgb(140, 144, 148)),
                    &Stroke { width: 4.0, ..Stroke::default() },
                    id,
                    None,
                );
            }
        }
    }
    let data = pm.data();
    let mut img = image::RgbImage::new(w as u32, h as u32);
    for (i, p) in img.pixels_mut().enumerate() {
        *p = image::Rgb([data[i * 4], data[i * 4 + 1], data[i * 4 + 2]]);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90))
        .unwrap();
    out.into_inner()
}

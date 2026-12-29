//! Password fields in pictures and lists (step 7 of docs/design/computer-control.md).

mod fake;
use base64::Engine;
use chausar_kernel::{Autonomy, Code};
use fake::{PID, fresh, mail};
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::json;

fn white(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255])).write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_field_is_covered_before_the_picture_leaves() {
    let app = mail();
    app.0.lock().unwrap().picture = white(600, 400);
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let r = agent.call("computer.screenshot", json!({"pid": PID})).await.unwrap();
    let png = base64::engine::general_purpose::STANDARD.decode(r["base64"].as_str().unwrap()).unwrap();
    let img = image::load_from_memory(&png).unwrap().to_rgba8();
    // The Password field is at (10, 260), 200 by 20.
    assert_ne!(img.get_pixel(100, 270).0, [255, 255, 255, 255], "the password field is covered");
    assert_eq!(img.get_pixel(100, 100).0, [255, 255, 255, 255], "the rest is not");
    // A region must stay inside the app's window.
    let e = agent
        .call("computer.screenshot", json!({"pid": PID, "region": [500.0, 300.0, 400.0, 400.0]}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_picture_when_the_field_in_focus_cannot_be_checked() {
    let app = mail();
    app.0.lock().unwrap().picture = white(600, 400);
    app.0.lock().unwrap().focus_unreadable = true;
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let e = agent.call("computer.screenshot", json!({"pid": PID})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    assert!(e.message.contains("password"), "{e:?}");
    assert!(!app.did().iter().any(|d| d == "picture"), "{:?}", app.did());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_never_holds_what_a_password_field_holds() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let r = agent.call("computer.tree", json!({"pid": PID})).await.unwrap();
    assert!(!r.to_string().contains("hunter2"), "{r}");
    k.shutdown().await;
}

#[tokio::test]
async fn a_named_window_never_falls_back_to_another_and_crops_preserve_the_mask() {
    let app = mail();
    app.0.lock().unwrap().picture = white(1200, 800);
    let (k, _, agent) = fresh(&app, Autonomy::Prepare).await;
    let e = agent.call("computer.screenshot", json!({"pid": PID,"window":9})).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound);
    assert!(app.did().is_empty());
    let shot = agent
        .call("computer.screenshot", json!({"pid":PID,"window":1,"region":[10.,200.,150.,100.]}))
        .await
        .unwrap();
    let png = base64::engine::general_purpose::STANDARD.decode(shot["base64"].as_str().unwrap()).unwrap();
    let img = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(img.dimensions(), (300, 200));
    assert_eq!(img.get_pixel(40, 20).0, [255, 255, 255, 255]);
    assert_ne!(img.get_pixel(40, 140).0, [255, 255, 255, 255]);
    k.shutdown().await;
}

#[tokio::test]
async fn region_crops_only_one_identified_window_and_refuses_ambiguous_or_unknown_owners() {
    let app = mail();
    app.0.lock().unwrap().picture = white(600, 400);
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    let input = json!({"question":"Read", "region":[10,200,150,100]});
    let shot = owner.call("computer.ask_region", input.clone()).await.unwrap();
    let png =
        base64::engine::general_purpose::STANDARD.decode(shot["image"]["base64"].as_str().unwrap()).unwrap();
    let img = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(img.dimensions(), (150, 100));
    assert_ne!(img.get_pixel(50, 70).0, [255; 4]);
    assert_eq!(shot["controls"]["nodes"], json!([]));
    for region in [[590, 390, 50, 50], [1100, 10, 20, 20], [0, 0, 0, 10]] {
        assert!(owner.call("computer.ask_region", json!({"question":"Read","region":region})).await.is_err());
    }
    {
        let mut w = app.0.lock().unwrap();
        let mut duplicate = w.windows[0].clone();
        duplicate.id += 1;
        w.windows.push(duplicate);
    }
    assert!(owner.call("computer.ask_region", input.clone()).await.is_err());
    assert!(agent.call("computer.screenshot", json!({"pid":PID})).await.is_err());
    {
        let mut w = app.0.lock().unwrap();
        let mut overlay = w.windows.pop().unwrap();
        overlay.pid += 1;
        overlay.bounds = [9., 199., 20., 20.];
        w.windows.insert(0, overlay);
    }
    assert!(owner.call("computer.ask_region", input).await.is_err());
    assert_eq!(app.did(), ["picture"]);
    k.shutdown().await;
}

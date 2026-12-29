//! Real workspace files, a scripted chat and the kernel's owner approval job.
mod common;
use chausar_files::{FilesModule, Store, model::File};
use chausar_kernel::{
    Actor, Clock, Code, Ctx, Role,
    approval::{self, Approval, ApprovalState},
    testkit,
};
use chausar_providers::testkit::{MODEL, PROVIDER, Scripted, Step, answer, call};
use common::*;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io::Cursor, sync::Arc};

const PROPOSE: &str = "agents.propose_profile";
const MAX: usize = 512 * 1024;

async fn desk() -> Desk {
    let brain = Scripted::echo();
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn bytes(format: ImageFormat) -> Vec<u8> {
    let picture =
        RgbImage::from_fn(
            12,
            4,
            |x, _| if (4..8).contains(&x) { Rgb([40, 160, 65]) } else { Rgb([245, 35, 80]) },
        );
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(picture).write_to(&mut out, format).unwrap();
    out.into_inner()
}

fn put(d: &Desk, name: &str, data: &[u8]) -> File {
    Store::new(d.k.clone())
        .write("owner", d.owner().workspace().unwrap(), name, data, Default::default())
        .unwrap()
}

fn selection(f: &File) -> Value {
    json!({"file_id":f.id,"version":f.version})
}

fn changes(target: &str, f: &File) -> Value {
    json!({"id":target,"changes":{
        "portrait":selection(f),"name":"Lina","instructions":"Count the parcels.",
        "ai":{"provider_id":PROVIDER,"model":MODEL}
    }})
}

fn card(d: &Desk, id: &str) -> Approval {
    d.k.db().read(|db| approval::get(db, id)).unwrap()
}

async fn send(d: &Desk, f: &File) -> String {
    let chat = d.chat().await;
    let sent = d
        .ok(
            "messages.send",
            json!({"conversation_id":chat,
                "text":"Use this picture for Leena. Rename her Lina, count the parcels and use scripted-1.",
                "files":[f.id], "expect_files":[{"id":f.id,"version":f.version,"sha256":f.sha256}]
            }),
        )
        .await;
    text(&sent, "run_id")
}

async fn author(d: &Desk, f: &File) -> Ctx {
    d.brain.then([Step::Hang]);
    let run_id = send(d, f).await;
    testkit::eventually("owner chat", || d.brain.seen().iter().any(|s| s.run_id == run_id)).await;
    d.owner().with_actor(Actor::Agent { agent_id: id(&d.lead().await), run_id })
}

async fn propose(d: &Desk, f: &File, input: Value) -> Approval {
    d.brain.then([call(PROPOSE, input), answer("Please check the profile.")]);
    let run = send(d, f).await;
    d.until(&run, "waiting").await;
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    card(d, &text(&calls[0], "approval_id"))
}

fn preview(a: &Approval) -> Value {
    json!({"id":a.input["id"],"proposal_id":a.id,"revision":a.facts.bound})
}

fn yes(a: &Approval) -> Value {
    json!({"id":a.id,"approve":true,"seen":a.facts.bound})
}

#[tokio::test(flavor = "multi_thread")]
async fn the_exact_reviewed_crop_saves_with_the_profile_for_all_three_formats() {
    for (format, name, length) in [
        (ImageFormat::Png, "नीम.png", MAX),
        (ImageFormat::Jpeg, "leaf.jpg", MAX - 1),
        (ImageFormat::WebP, "leaf.webp", 0),
    ] {
        let d = desk().await;
        let target = d.agent("Leena").await;
        let mut data = bytes(format);
        if length != 0 {
            data.resize(length, 0);
        }
        let f = put(&d, name, &data);
        let read = || d.ok("agents.get", json!({"id":target}));
        let before = read().await;
        let a = propose(&d, &f, changes(&target, &f)).await;
        assert!(d.brain.seen()[0].text().contains(&selection(&f).to_string()));
        assert!(
            a.facts
                .shown
                .iter()
                .any(|s| s.label == "Profile picture" && s.text == name && s.digest.is_some())
        );
        let request = preview(&a);
        let pixels = d.ok("agents.portrait", request.clone()).await;
        assert_eq!(pixels.as_str().unwrap().len(), 96 * 96 * 8);
        if format != ImageFormat::Jpeg {
            assert_eq!(pixels, "28a041ff".repeat(96 * 96));
        }
        assert!(!serde_json::to_string(&a).unwrap().contains(&pixels.as_str().unwrap()[..128]));
        let member = d.owner().with_actor(Actor::Person { device_id: "dev_view".into(), role: Role::Member });
        assert!(member.call("agents.portrait", request.clone()).await.is_err());
        for field in ["id", "proposal_id", "revision"] {
            let mut bad = request.clone();
            bad[field] = json!("different");
            assert!(d.call("agents.portrait", bad).await.is_err());
        }
        assert_eq!(read().await, before);
        d.ok("approvals.answer", yes(&a)).await;
        testkit::eventually("profile saved", || card(&d, &a.id).state == ApprovalState::Done).await;
        let saved = read().await;
        assert_eq!(saved["name"], "Lina");
        assert_eq!(saved["model"], MODEL);
        assert_eq!(saved["instructions"], "Count the parcels.");
        assert_eq!(d.ok("agents.portrait", json!({"id":target,"revision":saved["portrait"]})).await, pixels);
        assert!(d.call("agents.portrait", request).await.is_err());
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_missing_or_restricted_selection_blocks_the_preview_and_the_entire_save() {
    for reason in ["changed", "removed", "withheld", "policy", "missing blob", "tools"] {
        let d = desk().await;
        let target = d.agent("Leena").await;
        let f = put(&d, "leaf.png", &bytes(ImageFormat::Png));
        let read = || d.ok("agents.get", json!({"id":target}));
        let before = read().await;
        let a = propose(&d, &f, changes(&target, &f)).await;
        d.ok("agents.portrait", preview(&a)).await;
        match reason {
            "changed" => {
                put(&d, &f.name, &bytes(ImageFormat::WebP));
            }
            "removed" => {
                d.ok("files.remove", json!({"path":f.path})).await;
            }
            "withheld" => {
                d.ok("files.mark", json!({"id":f.id,"withheld":"Private"})).await;
            }
            "policy" => {
                let deny = json!({"title":"No file reads","rule":"deny","scope":{"tools":["files.read"]}});
                d.ok("permissions.save", json!({"policy":deny})).await;
            }
            "tools" => {
                d.ok("agents.update", json!({"id":id(&d.lead().await),"tools":[PROPOSE]})).await;
            }
            _ => std::fs::remove_file(Store::new(d.k.clone()).blob_path(&f.sha256).unwrap()).unwrap(),
        }
        assert!(d.call("agents.portrait", preview(&a)).await.is_err(), "{reason}");
        assert!(d.call("approvals.answer", yes(&a)).await.is_err(), "{reason}");
        assert_eq!(read().await, before, "{reason}");
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_substitute_path_or_unselected_picture_can_enter_a_review() {
    let d = desk().await;
    let target = d.agent("Leena").await;
    let data = bytes(ImageFormat::Png);
    let f = put(&d, "leaf.png", &data);
    let other = put(&d, "other.png", &data);
    let actor = author(&d, &f).await;
    for portrait in [
        selection(&other),
        json!({"file_id":f.id,"version":f.version+1}),
        json!({"file_id":"absent","version":1}),
        json!({"file_id":f.id}),
        json!({"path":"leaf.png"}),
        json!({"file_id":f.id,"version":f.version,"path":"leaf.png"}),
        json!({"generate":true}),
        json!("file:///tmp/leaf.png"),
    ] {
        let mut input = changes(&target, &f);
        input["changes"]["portrait"] = portrait;
        assert_ne!(actor.call(PROPOSE, input).await.unwrap_err().code, Code::ApprovalRequired);
    }
    let mut duplicate = changes(&target, &f);
    duplicate["deferred"] = json!(["portrait"]);
    assert_eq!(actor.call(PROPOSE, duplicate).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_skips_the_profile_hint_for_unusable_file_metadata() {
    for (name, data) in [
        ("empty.png", vec![]),
        ("oversize.png", vec![0; MAX + 1]),
        ("passcode=example.png", bytes(ImageFormat::Png)),
        ("logo.gif", b"GIF89a".to_vec()),
    ] {
        let d = desk().await;
        let f = put(&d, name, &data);
        let _author = author(&d, &f).await;
        let request = d.brain.last().unwrap();
        assert!(
            request.input.iter().any(|part| matches!(part, chausar_providers::runtime::Input::Image { .. })),
            "{name}"
        );
        assert!(!request.text().contains("changes.portrait"), "{name}");
        assert!(!request.text().contains(&selection(&f).to_string()), "{name}");
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn oversize_fake_transparent_and_unsupported_images_never_offer_a_partial_save() {
    let mut over = bytes(ImageFormat::Png);
    over.resize(MAX + 1, 0);
    let mut transparent = Cursor::new(Vec::new());
    DynamicImage::new_rgba8(3, 2).write_to(&mut transparent, ImageFormat::Png).unwrap();
    for data in [
        over,
        b"<svg/>".to_vec(),
        b"GIF89a".to_vec(),
        transparent.into_inner(),
        bytes(ImageFormat::Png)[..20].to_vec(),
    ] {
        let d = desk().await;
        let target = d.agent("Leena").await;
        let f = put(&d, "leaf.png", &data);
        let actor = author(&d, &f).await;
        let error = actor.call(PROPOSE, changes(&target, &f)).await.unwrap_err();
        assert_eq!(error.code, Code::InvalidInput, "{error:?}");
        assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
        assert_eq!(d.ok("agents.get", json!({"id":target})).await["name"], "Leena");
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_alone_can_be_chosen_then_removed_only_by_review() {
    let d = desk().await;
    let target = d.agent("Leena").await;
    let f = put(&d, "leaf.png", &bytes(ImageFormat::Png));
    let a = propose(&d, &f, json!({"id":target,"changes":{"portrait":selection(&f)}})).await;
    d.ok("approvals.answer", yes(&a)).await;
    testkit::eventually("picture saved", || card(&d, &a.id).state == ApprovalState::Done).await;
    let Actor::Agent { run_id, .. } = &a.actor else { unreachable!() };
    d.until(run_id, "done").await;
    let actor = management::caller(&d, &d.agent("Ria").await).await;
    let error =
        actor.call(PROPOSE, json!({"id":target,"changes":{"remove_portrait":true}})).await.unwrap_err();
    assert_eq!(error.code, Code::ApprovalRequired, "{error:?}");
    let a = card(&d, &text(&error.data.unwrap(), "approval_id"));
    assert!(d.ok("agents.get", json!({"id":target})).await["portrait"].is_string());
    d.ok("approvals.answer", yes(&a)).await;
    testkit::eventually("picture removed", || card(&d, &a.id).state == ApprovalState::Done).await;
    assert!(d.ok("agents.get", json!({"id":target})).await["portrait"].is_null());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_revocation_or_a_failed_profile_write_rolls_back_the_whole_edit() {
    for revoke in [true, false] {
        let d = desk().await;
        let target = d.agent("Leena").await;
        let original = "aa5511ff".repeat(96 * 96);
        d.ok("agents.set_portrait", json!({"id":target,"previous":"","rgba":original})).await;
        let before = d.ok("agents.get", json!({"id":target})).await;
        let f = put(&d, "leaf.png", &bytes(ImageFormat::Png));
        let a = propose(&d, &f, changes(&target, &f)).await;
        let path = d.home.dir("approval-locks").unwrap().join(hex::encode(Sha256::digest(&a.id)));
        let lock = std::fs::File::create(path).unwrap();
        lock.try_lock().unwrap();
        assert_eq!(d.ok("approvals.answer", yes(&a)).await["state"], "approved");
        let key = format!("approval:{}", a.id);
        testkit::eventually("the approved call is waiting", || {
            d.owner()
                .read(|db| {
                    Ok(db.prepare(
                "SELECT 1 FROM jobs WHERE kind='kernel.approved_call' AND state='waiting' AND wait_for=?"
            )?.exists([&key])?)
                })
                .unwrap()
        })
        .await;
        if revoke {
            d.ok("files.mark", json!({"id":f.id,"withheld":"Waiting for permission"})).await;
        } else {
            // The portrait row is written before the companion fields. Simulate a
            // database failure between these two writes, after every review check.
            d.owner()
                .write(|tx| {
                    tx.execute_batch(
                        "CREATE TEMP TRIGGER no_rename BEFORE UPDATE OF name ON main.agents
                    WHEN NEW.name='Lina' BEGIN SELECT RAISE(ABORT,'fixture'); END;",
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        drop(lock);
        d.clock.advance(2_000);
        testkit::eventually("proposal failed", || card(&d, &a.id).state == ApprovalState::Failed).await;
        let after = d.ok("agents.get", json!({"id":target})).await;
        assert_eq!(after, before);
        assert_eq!(
            d.ok("agents.portrait", json!({"id":target,"revision":before["portrait"]})).await,
            original
        );
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_own_profile_chat_checks_the_attachment_again_after_exclusion() {
    for exclude in [true, false] {
        let d = desk().await;
        let target = d.agent("Leena").await;
        let f = put(&d, "leaf.png", &bytes(ImageFormat::Png));
        let chat = id(&d.ok("conversations.create", json!({"agent_ids":[target]})).await);
        let input =
            json!({"id":target,"changes":{"portrait":selection(&f),"instructions":"Check the count."}});
        d.brain.then([call(PROPOSE, input), answer("Check your selection.")]);
        let sent = d
            .ok(
                "messages.send",
                json!({"conversation_id":chat,"files":[f.id],
            "text":"Use this picture for your profile and check the count."}),
            )
            .await;
        let run = text(&sent, "run_id");
        d.until(&run, "waiting").await;
        let calls = d.ok("runs.calls", json!({"id":run})).await;
        let a = card(&d, &text(&calls[0], "approval_id"));
        let seen = d.ok("agents.portrait", preview(&a)).await;
        if exclude {
            let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
            let message =
                messages.as_array().unwrap().iter().find(|m| m["id"] == sent["message_id"]).unwrap();
            d.ok(
                "messages.exclude_image",
                json!({"conversation_id":chat,"message_id":message["id"],
                "part":1,"file_id":f.id,"expected_updated_at":message["updated_at"]}),
            )
            .await;
            assert!(d.call("agents.portrait", preview(&a)).await.is_err());
            assert!(d.call("approvals.answer", yes(&a)).await.is_err());
            let before = d.ok("agents.get", json!({"id":target})).await;
            assert!(before["portrait"].is_null());
            assert_ne!(before["instructions"], "Check the count.");
        } else {
            d.ok("approvals.answer", yes(&a)).await;
            testkit::eventually("own profile saved", || card(&d, &a.id).state == ApprovalState::Done).await;
            let saved = d.ok("agents.get", json!({"id":target})).await;
            assert_eq!(saved["instructions"], "Check the count.");
            assert_eq!(
                d.ok("agents.portrait", json!({"id":target,"revision":saved["portrait"]})).await,
                seen
            );
        }
        d.k.shutdown().await;
    }
}

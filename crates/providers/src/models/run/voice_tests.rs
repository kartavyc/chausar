//! Exercise the real catalogue readers, attachment validation and JSON bodies without HTTP.
use super::*;
use crate::VoiceAttachment;
use crate::models::{
    chat::{Chat, Flavour},
    gemini::Gemini,
    responses::Responses,
};
use base64::{Engine, engine::general_purpose::STANDARD};

fn audio() -> String {
    let mut wav = b"RIFF".to_vec();
    wav.extend(6436u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(16_000u32.to_le_bytes());
    wav.extend(32_000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(6400u32.to_le_bytes());
    wav.resize(6444, 0);
    STANDARD.encode(wav)
}

fn payload(wire: &dyn Wire, info: Option<ModelInfo>, share: bool) -> Value {
    payload_for(wire, info, share.then_some("sample"))
}

fn payload_for(wire: &dyn Wire, info: Option<ModelInfo>, approved: Option<&str>) -> Value {
    let model = info.as_ref().map_or("sample", |m| &m.id).to_owned();
    let clip = approved.and_then(|id| VoiceAttachment::wav(id.into(), audio()));
    let mut talk = vec![];
    let mut voice = add_user(wire, &mut talk, &[Part::Text("कल क्या है?".into())], &model, clip);
    let ask = Ask {
        model,
        system: String::new(),
        talk,
        tools: vec![],
        may_call: false,
        effort: None,
        service_tier: None,
        info,
        format: None,
        without: vec![],
        official: true,
        cache: CacheMode::Default,
        review_output_limit: None,
    };
    let first = request_body(wire, &ask, &mut voice);
    assert!(voice.is_none());
    assert!(!format!("{ask:?}").contains("UklGR"));
    let retry = request_body(wire, &ask, &mut voice);
    assert!(!retry.to_string().contains("UklGR"));
    assert!(retry.to_string().contains("कल क्या है?"));
    first
}

#[test]
fn gemini_keeps_the_transcript_and_original_wav_together_only_when_approved() {
    let catalog = json!({"models":[{"name":"models/sample","inputModalities":["TEXT","AUDIO"]}]});
    let model = Gemini.models(&catalog).pop().unwrap();
    let body = payload(&Gemini, Some(model.clone()), true);
    assert_eq!(body["store"], false);
    assert_eq!(
        body["input"][0]["content"],
        json!([
            {"type":"text","text":"कल क्या है?"},
            {"type":"audio","mime_type":"audio/wav","data":audio()}
        ])
    );
    assert_eq!(
        payload(&Gemini, Some(model), false)["input"][0]["content"],
        json!([{"type":"text","text":"कल क्या है?"}])
    );
    let muted = Gemini
        .models(&json!({"models":[{"name":"models/gemini-2.5-flash","inputModalities":["TEXT"]}]}))
        .pop();
    assert!(!payload_for(&Gemini, muted, Some("gemini-2.5-flash")).to_string().contains(&audio()));
}

#[test]
fn chat_audio_requires_input_support_and_a_compatible_wire() {
    let chat = Chat(Flavour::OpenRouter);
    let model = chat
        .models(&json!({"data":[{"id":"sample","architecture":{"input_modalities":["text","audio"]}}]}))
        .pop();
    let expected = json!([{"type":"text","text":"कल क्या है?"},{"type":"input_audio","input_audio":{"format":"wav","data":audio()}}]);
    let shared = payload(&chat, model.clone(), true);
    assert_eq!(shared["messages"][0]["content"], expected);
    assert_eq!(shared["provider"]["allow_fallbacks"], false);
    let clip = VoiceAttachment::wav("sample".into(), audio());
    let empty = [Part::Text("  ".into())];
    assert!(add_user(&chat, &mut vec![], &empty, "sample", clip).is_none());
    let custom = Chat(Flavour::Other);
    let explicit = custom.models(&json!({"data":[{"id":"sample","input_modalities":["audio"]}]})).pop();
    let compatible = payload(&custom, explicit, true);
    assert_eq!(compatible["messages"][0]["content"], expected);
    assert!(compatible.get("provider").is_none());
    let ordinary = payload(&chat, model.clone(), false);
    assert_eq!(ordinary["messages"][0]["content"], "कल क्या है?");
    assert!(ordinary.get("provider").is_none());
    let output_only =
        chat.models(&json!({"data":[{"id":"sample","architecture":{"output_modalities":["audio"]}}]})).pop();
    for info in [output_only, None] {
        assert_eq!(payload(&chat, info, true)["messages"][0]["content"], "कल क्या है?");
    }
    for body in [payload(&Responses, model.clone(), true), payload(&Chat(Flavour::Ollama), model, true)] {
        assert!(!body.to_string().contains(&audio()));
        assert!(body.to_string().contains("कल क्या है?"));
    }
}

#[test]
fn voice_never_follows_a_backup_model_or_an_automatic_route() {
    let chat = Chat(Flavour::OpenRouter);
    for id in ["backup", "openrouter/auto", "openrouter/free", "default", "auto"] {
        let info = chat
            .models(&json!({"data":[{"id":id,"architecture":{"input_modalities":["text","audio"]}}]}))
            .pop()
            .unwrap();
        let approved = if id == "backup" { "sample" } else { id };
        let body = payload_for(&chat, Some(info), Some(approved));
        assert_eq!(body["model"], id);
        assert_eq!(body["messages"][0]["content"], "कल क्या है?");
        assert!(!body.to_string().contains(&audio()));
    }
}

#[test]
fn voice_rejects_truncated_oversized_or_non_pcm_recordings() {
    let mut bytes = STANDARD.decode(audio()).unwrap();
    bytes[20] = 3;
    for invalid in
        ["invalid".to_owned(), STANDARD.encode(&bytes), STANDARD.encode(&bytes[..44]), "A".repeat(5_120_061)]
    {
        assert!(VoiceAttachment::wav("sample".into(), invalid).is_none());
    }
}

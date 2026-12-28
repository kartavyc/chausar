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
    let model = "sample".to_owned();
    let clip = share.then(|| VoiceAttachment::wav(model.clone(), audio()).unwrap());
    let user = user_input(wire, &[Part::Text("कल क्या है?".into())], info.as_ref(), clip);
    wire.body(&Ask {
        model,
        system: String::new(),
        talk: vec![user],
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
    })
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
    assert!(!payload(&Gemini, muted, true).to_string().contains(&audio()));
}

#[test]
fn chat_audio_requires_input_support_and_a_compatible_wire() {
    let chat = Chat(Flavour::OpenRouter);
    let model = chat
        .models(&json!({"data":[{"id":"sample","architecture":{"input_modalities":["text","audio"]}}]}))
        .pop();
    let expected = json!([{"type":"text","text":"कल क्या है?"},{"type":"input_audio","input_audio":{"format":"wav","data":audio()}}]);
    assert_eq!(payload(&chat, model.clone(), true)["messages"][0]["content"], expected);
    let custom = Chat(Flavour::Other);
    let explicit = custom.models(&json!({"data":[{"id":"sample","input_modalities":["audio"]}]})).pop();
    assert_eq!(payload(&custom, explicit, true)["messages"][0]["content"], expected);
    assert_eq!(payload(&chat, model.clone(), false)["messages"][0]["content"], "कल क्या है?");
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
fn voice_rejects_truncated_oversized_or_non_pcm_recordings() {
    let mut bytes = STANDARD.decode(audio()).unwrap();
    bytes[20] = 3;
    for invalid in
        ["invalid".to_owned(), STANDARD.encode(&bytes), STANDARD.encode(&bytes[..44]), "A".repeat(5_120_061)]
    {
        assert!(VoiceAttachment::wav("sample".into(), invalid).is_none());
    }
}

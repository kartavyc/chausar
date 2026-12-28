//! Only data present on the original event. Never keep signed URLs, rich
//! previews, remote file handles or fetch a file using the bot's credentials.
use crate::connector::Attachment;
use serde_json::{Value, json};

pub(super) fn files(items: &Value, slack: bool) -> (Vec<Attachment>, Value) {
    let mut files = Vec::new();
    let mut previews = Vec::new();
    for item in items.as_array().into_iter().flatten().take(10) {
        let name = item[if slack { "name" } else { "filename" }].as_str().unwrap_or_default();
        if name.trim().is_empty()
            || name.len() > 255
            || name.chars().any(char::is_control)
            || item["is_external"] == true
            || item["mode"] == "external"
            || item["file_access"].as_str().is_some_and(|access| access != "visible")
        {
            continue;
        }
        let mime = item[if slack { "mimetype" } else { "content_type" }]
            .as_str()
            .filter(|s| s.len() <= 100 && !s.chars().any(char::is_control))
            .unwrap_or("application/octet-stream");
        let preview = item["preview"].as_str().filter(|s| {
            slack && mime.starts_with("text/") && !s.trim().is_empty() && s.len() <= 4096 && !s.contains('\0')
        });
        previews.push(preview);
        files.push(Attachment {
            name: name.into(),
            mime: mime.into(),
            size: item["size"].as_u64().unwrap_or(0),
            reference: None,
        });
    }
    let meta = if previews.iter().any(Option::is_some) {
        json!({"slack_file_previews":previews})
    } else {
        Value::Null
    };
    (files, meta)
}

#[test]
fn only_bounded_inline_text_from_the_same_attachment_is_kept() {
    let (files, meta) = files(
        &json!([
            {"name":"external","is_external":true,"preview":"external"},
            {"name":"image","mimetype":"image/png","preview":"binary","url_private":"sensitive"},
            {"name":"notes.txt","mimetype":"text/plain","size":4,"preview":"read","preview_highlight":"html"},
            {"name":"long","mimetype":"text/plain","preview":"a".repeat(4097)}
        ]),
        true,
    );
    assert_eq!(files.len(), 3);
    assert!(files.iter().all(|a| a.reference.is_none()));
    assert_eq!(meta, json!({"slack_file_previews":[null,"read",null]}));
}

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_files::FilesModule;
use chausar_kernel::{Code, testkit};
use serde_json::json;

// Build an image-only PDF with two visibly different pages and a document-supplied action.
fn scan(shades: [u8; 2]) -> Vec<u8> {
    fn stream(dict: &str, bytes: &[u8]) -> Vec<u8> {
        let mut object = format!("<< {dict} /Length {} >>\nstream\n", bytes.len()).into_bytes();
        object.extend(bytes);
        object.extend(b"\nendstream");
        object
    }
    let catalog = b"<< /Type /Catalog /Pages 2 0 R /OpenAction << /S /JavaScript /JS (app.launchURL\\(\"https://preview.invalid/\"\\)) >> >>";
    let mut objects = vec![catalog.to_vec(), b"<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>".to_vec()];
    for (offset, shade) in shades.into_iter().enumerate() {
        let image = 4 + offset * 3;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 112 224] /Resources << /XObject << /Scan {image} 0 R >> >> /Contents {} 0 R >>", image + 1).into_bytes());
        objects.push(stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[shade, 255, shade, shade],
        ));
        objects.push(stream("", b"q 112 0 0 224 0 0 cm /Scan Do Q"));
    }
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut xref = b"xref\n0 9\n0000000000 65535 f \n".to_vec();
    for (i, body) in objects.into_iter().enumerate() {
        xref.extend(format!("{:010} 00000 n \n", pdf.len()).bytes());
        pdf.extend(format!("{} 0 obj\n", i + 1).bytes());
        pdf.extend(body);
        pdf.extend(b"\nendobj\n");
    }
    let start = pdf.len();
    pdf.extend(xref);
    pdf.extend(format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n").bytes());
    pdf
}

#[tokio::test]
async fn pdf_pages_are_rasterized_from_the_reviewed_revision_when_supported() {
    let kernel = testkit::kernel(vec![Box::new(FilesModule::default())]).await;
    let owner = testkit::owner(&kernel);
    let path = "Reviewed scan.pdf";
    let reviewed = owner
        .call("files.write", json!({ "path": path, "base64": STANDARD.encode(scan([0, 128])) }))
        .await
        .unwrap();
    let id = &reviewed["id"];
    let hash = &reviewed["sha256"];
    let replaced = owner
        .call(
            "files.write",
            json!({ "path": path, "base64": STANDARD.encode(scan([224, 255])), "expect_version": 1 }),
        )
        .await
        .unwrap();
    let preview = owner
        .call("files.preview", json!({ "id": id, "version": 1, "reviewed_sha256": hash }))
        .await
        .unwrap();
    assert_eq!(preview["pages"], 2);
    assert_eq!(preview["text"], "");
    assert!(preview["pdf_png"].is_null());
    let pinned = |page| json!({ "id": id, "version": 1, "pdf_page": page, "reviewed_sha256": hash });
    let first = owner.call("files.preview", pinned(1)).await.unwrap();
    if preview["pdf_layout"] == true {
        let second = owner.call("files.preview", pinned(2)).await.unwrap();
        let current =
            owner.call("files.preview", json!({ "id": id, "version": 2, "pdf_page": 1 })).await.unwrap();
        assert_eq!(first["pages"], 2);
        assert_ne!(first["pdf_png"], second["pdf_png"]);
        assert_ne!(first["pdf_png"], current["pdf_png"]);
        for page in [&first, &second, &current] {
            let png = STANDARD.decode(page["pdf_png"].as_str().expect("page image")).unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(&png[16..24], &[0, 0, 1, 244, 0, 0, 3, 232], "original 1:2 aspect ratio");
        }
        assert!(owner.call("files.preview", pinned(3)).await.unwrap()["pdf_png"].is_null());
    } else {
        assert!(first["pdf_png"].is_null());
    }
    for pdf_page in [None, Some(1)] {
        let err = owner
            .call(
                "files.preview",
                json!({
                    "id": id, "version": 1, "pdf_page": pdf_page, "reviewed_sha256": replaced["sha256"]
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, Code::NotFound);
    }
    let no_version = owner.call("files.preview", json!({ "id": id, "pdf_page": 1 })).await.unwrap_err();
    assert_eq!(no_version.code, Code::NotFound);
    let replaced = owner
        .call(
            "files.write",
            json!({ "path": path, "base64": STANDARD.encode(b"GIF89a"), "expect_version": 2 }),
        )
        .await
        .unwrap();
    assert_eq!(replaced["mime"], "image/gif");
    let after_replace = owner.call("files.preview", pinned(1)).await.unwrap();
    assert_eq!(after_replace["kind"], "pdf");
    assert_eq!(after_replace["pdf_png"], first["pdf_png"]);
    let text = owner.call("files.preview", json!({ "id": id, "version": 1 })).await.unwrap();
    assert_eq!(text["kind"], "pdf");
    assert_eq!(text["pages"], 2);
    owner.call("files.remove", json!({ "path": path })).await.unwrap();
    assert_eq!(owner.call("files.preview", pinned(1)).await.unwrap_err().code, Code::NotFound);
}

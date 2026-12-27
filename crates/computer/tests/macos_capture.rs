#![cfg(target_os = "macos")]

#[test]
fn native_window_selection_and_in_memory_png_use_only_simulated_content() {
    use std::process::Command;
    let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("capture-fixture");
    let build = Command::new("clang")
        .args(["-fobjc-arc", "-fblocks", "-Wall", "-Wextra", "-Werror", "tests/fixture/Capture.m"])
        .args(["-framework", "Foundation", "-framework", "CoreGraphics", "-framework", "ImageIO"])
        .args(["-framework", "AppKit", "-framework", "ScreenCaptureKit", "-o"])
        .arg(&out)
        .status()
        .unwrap();
    assert!(build.success());
    assert!(Command::new(out).status().unwrap().success());
}

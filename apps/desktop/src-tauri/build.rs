fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let sources = [
            "src/selection_reader.m",
            "src/selection_panel.m",
            "src/element_picker.m",
            "src/quit_guard.m",
            "src/notify/mac.m",
        ];
        for source in sources.iter().copied().chain([
            "src/selection_access.h",
            "src/selection_reader.h",
            "src/quit_guard.h",
        ]) {
            println!("cargo:rerun-if-changed={source}");
        }
        cc::Build::new().files(sources).flag("-fobjc-arc").flag("-fblocks").compile("selection_reader");
        for framework in [
            "AppKit",
            "ApplicationServices",
            "AVFoundation",
            "Carbon",
            "CoreGraphics",
            "Foundation",
            "UserNotifications",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    tauri_build::build()
}

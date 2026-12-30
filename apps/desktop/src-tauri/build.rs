fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let sources = [
            "src/selection_reader.m",
            "src/selection_panel.m",
            "src/element_picker.m",
            "src/quit_guard.m",
            "src/appearance.m",
            "src/dock/placement.m",
            "src/notify/mac.m",
        ];
        for source in sources.iter().copied().chain([
            "src/selection_access.h",
            "src/selection_reader.h",
            "src/quit_guard.h",
        ]) {
            println!("cargo:rerun-if-changed={source}");
        }
        let mut objc = cc::Build::new();
        objc.files(sources).flag("-fobjc-arc").flag("-fblocks").compile("selection_reader");
        // Clang emits a runtime call for @available when targeting older macOS.
        // The Rust linker omits Clang's default libraries, including that helper.
        let runtime = objc
            .get_compiler()
            .to_command()
            .arg("-print-file-name=libclang_rt.osx.a")
            .output()
            .expect("locate the macOS Clang runtime");
        let path = std::str::from_utf8(&runtime.stdout).expect("Clang runtime path").trim();
        let archive = std::path::Path::new(path);
        assert!(runtime.status.success() && archive.is_file(), "missing macOS Clang runtime: {path}");
        println!("cargo:rustc-link-search=native={}", archive.parent().unwrap().display());
        println!("cargo:rustc-link-lib=static:-bundle=clang_rt.osx");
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

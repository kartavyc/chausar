fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let source = "src/selection_reader.m";
        println!("cargo:rerun-if-changed={source}");
        cc::Build::new().file(source).flag("-fobjc-arc").flag("-fblocks").compile("selection_reader");
        for framework in ["AppKit", "ApplicationServices", "AVFoundation", "Carbon", "Foundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    tauri_build::build()
}

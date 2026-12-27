fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let source = "src/platform/capture.m";
        println!("cargo:rerun-if-changed={source}");
        // cc otherwise uses the build SDK as the minimum OS and folds
        // away availability checks, even for a binary that supports older Macs.
        println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
        let minimum = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".into());
        cc::Build::new()
            .env("MACOSX_DEPLOYMENT_TARGET", minimum)
            .file(source)
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("chausar_capture");
        for framework in ["Foundation", "ScreenCaptureKit", "ImageIO"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}

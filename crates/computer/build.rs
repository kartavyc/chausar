fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let process = "src/platform/process.c";
        println!("cargo:rerun-if-changed={process}");
        let source = "src/platform/capture.m";
        println!("cargo:rerun-if-changed={source}");
        // cc otherwise uses the build SDK as the minimum OS and folds
        // away availability checks, even for a binary that supports older Macs.
        println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
        let minimum = std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".into());
        cc::Build::new().env("MACOSX_DEPLOYMENT_TARGET", &minimum).file(process).compile("chausar_process");
        let mut build = cc::Build::new();
        build
            .env("MACOSX_DEPLOYMENT_TARGET", minimum)
            .file(source)
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("chausar_capture");
        // @available expands to a compiler-rt version check on older deployment
        // targets. rustc links without Clang's default libraries, and release
        // optimization can remove incidental references from other crates.
        let resource = build
            .get_compiler()
            .to_command()
            .arg("--print-resource-dir")
            .output()
            .expect("locate the macOS Clang runtime");
        assert!(resource.status.success(), "Clang did not report its runtime directory");
        let dir = String::from_utf8(resource.stdout).expect("Clang resource directory");
        println!("cargo:rustc-link-search=native={}/lib/darwin", dir.trim());
        println!("cargo:rustc-link-lib=static:-bundle=clang_rt.osx");
        for framework in ["Foundation", "AppKit", "ScreenCaptureKit", "ImageIO"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/macos.m");
        println!("cargo:rerun-if-changed=src/macos_titlebar.m");
        cc::Build::new()
            .file("src/macos.m")
            .file("src/macos_titlebar.m")
            .flag("-fobjc-arc")
            .compile("nefkon_macos");
        for framework in [
            "Accelerate",
            "AppKit",
            "AVFoundation",
            "CoreImage",
            "ImageIO",
            "CoreGraphics",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}

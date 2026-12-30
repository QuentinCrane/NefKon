fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("TARGET").as_deref() == Ok("aarch64-apple-darwin") {
        println!("cargo:rerun-if-changed=src/preview.m");
        println!("cargo:rerun-if-changed=src/nef_decode.c");
        cc::Build::new()
            .file("src/preview.m")
            .flag("-fobjc-arc")
            .compile("nefkon_preview");
        cc::Build::new()
            .file("src/nef_decode.c")
            .opt_level(3)
            .compile("nefkon_nef_decode");
        for name in ["Foundation", "Metal"] {
            println!("cargo:rustc-link-lib=framework={name}");
        }
    }
}

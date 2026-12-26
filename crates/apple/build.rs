fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("TARGET").as_deref() == Ok("aarch64-apple-darwin") {
        println!("cargo:rerun-if-changed=src/preview.m");
        cc::Build::new()
            .file("src/preview.m")
            .flag("-fobjc-arc")
            .compile("nefkon_preview");
        for name in ["Foundation", "Metal"] {
            println!("cargo:rustc-link-lib=framework={name}");
        }
    }
}

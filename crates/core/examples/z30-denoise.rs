fn main() -> nefkon_core::Result<()> {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    if a.len() != 3 {
        return Err("usage: z30-denoise prepare|finish FILE.NEF RUN_DIR".into());
    }
    nefkon_core::render::lab::run(
        a[0].to_str().unwrap_or_default(),
        a[1].as_ref(),
        a[2].as_ref(),
    )
}

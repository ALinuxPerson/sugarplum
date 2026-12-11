fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/xpc_blocks.c");
        cc::Build::new()
            .file("src/xpc_blocks.c")
            .flag("-fblocks")
            .compile("a4d_xpc_blocks");
    }
}

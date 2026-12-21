//! Compiles the Objective-C bridge.

fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var_os("CARGO_FEATURE_FRAMEWORKS").is_some()
    {
        println!("cargo:rerun-if-changed=src/darwin_bridge.m");
        cc::Build::new()
            .file("src/darwin_bridge.m")
            .compile("sugarplum_darwin_bridge");
    }
}

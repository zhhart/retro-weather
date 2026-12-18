// Embeds the application icon and version info into Windows executables.
fn main() {
    println!("cargo:rerun-if-changed=assets/weather.rc");
    println!("cargo:rerun-if-changed=assets/weather.ico");
    println!("cargo:rerun-if-changed=assets/weather.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/weather.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("failed to embed Windows resources");
    }
}

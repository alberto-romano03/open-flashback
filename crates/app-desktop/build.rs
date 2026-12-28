//! Embeds the icon, the version and the Windows manifest: per-monitor
//! high-DPI, UTF-8, long paths.

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest::embed_manifest(embed_manifest::new_manifest("OpenFlashback"))?;
        winresource::WindowsResource::new()
            .set_icon("app.ico")
            .set("ProductName", "OpenFlashback")
            .set("FileDescription", "OpenFlashback")
            .set("OriginalFilename", "OpenFlashback.exe")
            .compile()?;
    }
    Ok(())
}

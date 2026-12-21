// Embeds the app icon and version info into the Windows exe.
// Regenerate the icon with `node tools/make-icon.mjs`.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "VibeClicker")
            .set("FileDescription", "VibeClicker auto clicker")
            .set("CompanyName", "dobriux");
        res.compile()
            .expect("failed to embed the Windows icon resource");
    }
}

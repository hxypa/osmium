fn main() {
    // Embed the app icon into Osmium.exe on Windows builds.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Osmium by hxypa");
        res.set("FileDescription", "Osmium download manager by hxypa");
        res.set("CompanyName", "hxypa");
        res.set("LegalCopyright", "Copyright (c) 2026 hxypa");
        if let Err(e) = res.compile() {
            println!("cargo:warning=couldn't embed icon: {e}");
        }
    }
}

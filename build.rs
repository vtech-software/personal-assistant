// Embeds the V-tech icon and version details into the Windows .exe
// (what Explorer, the taskbar and Task Manager › Startup apps show).
fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico")
            .set("ProductName", "Jarvis")
            .set("FileDescription", "Jarvis personal assistant")
            .set("CompanyName", "V-tech Software LLC")
            .set("LegalCopyright", "© 2026 V-tech Software LLC. Licensed under the MIT License.");
        if let Err(e) = res.compile() {
            panic!("Could not embed the icon into the .exe: {e}");
        }
    }
}

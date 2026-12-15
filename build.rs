fn main() {
    println!("cargo:rerun-if-changed=ui/aura.ico");
    winresource::WindowsResource::new()
        .set_icon("ui/aura.ico")
        .set("ProductName", "Internet Aura Manager")
        .set("CompanyName", "Sidhant")
        .set("LegalCopyright", "Copyright © 2026 Sidhant")
        .set("FileDescription", "Internet Aura Manager")
        .compile()
        .expect("Windows SDK resource compiler");
}

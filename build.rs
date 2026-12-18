fn main() {
    println!("cargo:rerun-if-changed=ui/aura.ico");
    for name in ["AURA_CHROME_STORE_ID", "AURA_EDGE_STORE_ID"] {
        println!("cargo:rerun-if-env-changed={name}");
        if let Ok(id) = std::env::var(name)
            && !id.is_empty()
        {
            assert!(
                id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)),
                "{name} must be the published extension's 32-character ID."
            );
        }
    }
    winresource::WindowsResource::new()
        .set_icon("ui/aura.ico")
        .set("ProductName", "Internet Aura Manager")
        .set("CompanyName", "Sidhant")
        .set("LegalCopyright", "Copyright © 2026 Sidhant")
        .set("FileDescription", "Internet Aura Manager")
        .compile()
        .expect("Windows SDK resource compiler");
}

// Gives server-smithy.exe its icon, version info and Windows settings.
fn main() {
    println!("cargo:rerun-if-changed=assets/anvil.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/anvil.ico");
        r.set_manifest_file("assets/app.manifest");
        r.set("ProductName", "Server Smithy");
        r.set("FileDescription", "Server Smithy");
        r.set("OriginalFilename", "Server Smithy.exe");
        if let Err(e) = r.compile() {
            println!("cargo:warning=no icon in the exe: {}", e);
        }
    }
}

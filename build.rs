// Puts the anvil icon and version info into server-smithy.exe on Windows.
fn main() {
    println!("cargo:rerun-if-changed=assets/app-gnu.o");
    println!("cargo:rerun-if-changed=assets/app-msvc.res");
    println!("cargo:rerun-if-env-changed=SMITHY_NO_ICON");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || std::env::var("SMITHY_NO_ICON").is_ok() {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let file = if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") { "app-msvc.res" } else { "app-gnu.o" };
    let path = std::path::Path::new(&dir).join("assets").join(file);
    if path.exists() {
        println!("cargo:rustc-link-arg-bins={}", path.display());
    }
}

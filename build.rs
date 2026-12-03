//! Embeds the icons in the executable. The file name is the resource number.

fn main() {
    println!("cargo:rerun-if-changed=assets/icons");
    let mut resource = winresource::WindowsResource::new();
    for entry in std::fs::read_dir("assets/icons").expect("assets/icons") {
        let path = entry.expect("assets/icons").path();
        if let (Some(file), Some(id)) = (path.to_str(), path.file_stem().and_then(|s| s.to_str())) {
            resource.set_icon_with_id(file, id);
        }
    }
    resource
        .set("ProductName", "Fluxer Lite")
        .set("FileDescription", "Fluxer Lite")
        .compile()
        .expect("Windows SDK resource compiler");
}

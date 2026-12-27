fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico") // resource id 1
        .set("ProductName", "Music Camera - DSO")
        .set("FileDescription", "Music Camera - DSO")
        .compile()
        .expect("embedding the icon");
}

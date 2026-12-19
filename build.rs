//! Windows'ta .exe dosyasına simgeyi gömer; GPUI pencere simgesini de buradan (kaynak 1) alır.

const ICON: &str = "assets/icon/CmdNemo.ico";

fn main() {
    println!("cargo::rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon_with_id(ICON, "1")
            .set("ProductName", "CmdNemo")
            .set("FileDescription", "CmdNemo")
            .compile()
            .expect("Windows simgesi gömülemedi");
    }
}

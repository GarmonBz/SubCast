//! Gives the program file its icon and name, as Explorer and the taskbar show them.

fn main() {
    let icon = "../../assets/windows/icon.ico";
    println!("cargo:rerun-if-changed={icon}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut file = winresource::WindowsResource::new();
        file.set_icon(icon)
            .set("ProductName", "SubCast")
            .set("FileDescription", "SubCast");
        file.compile().expect("the Windows resource compiler works");
    }
}

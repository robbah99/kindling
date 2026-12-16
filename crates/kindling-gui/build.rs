//! Windows: embed the app icon and version info into the .exe.
fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon/icon.ico");
        res.set("ProductName", "Kindling");
        res.set(
            "FileDescription",
            "Kindling – editor for the Atomic AmpliFire",
        );
        res.compile().expect("embedding the Windows icon");
    }
    println!("cargo:rerun-if-changed=../../assets/icon/icon.ico");
}

fn main() {
    println!("cargo:rerun-if-changed=windows/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("windows/icon.ico").compile().expect("ícone do .exe");
}

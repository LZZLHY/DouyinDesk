fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("FileDescription", "抖音原画下载器");
        resource.set("ProductName", "DouyinDesk");
        let version = format!("{}.0", env!("CARGO_PKG_VERSION"));
        resource.set("FileVersion", &version);
        resource.set("ProductVersion", &version);
        resource.set(
            "LegalCopyright",
            "Copyright (C) 2026 DouyinDesk contributors, GPL-3.0-only",
        );
        resource.compile().expect("编译 Windows 图标资源失败");
    }
}

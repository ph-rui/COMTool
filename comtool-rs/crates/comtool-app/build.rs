//! 把 `assets/icon.res` 链接进 Windows 可执行文件。
//!
//! `icon.res` 由 `assets/icon.rc` 经 Windows SDK `rc.exe` 生成（ID 1 引用
//! `logo.ico`），提交在仓库里，构建时不依赖 `rc.exe`。资源脚本是纯 PE
//! 资源对象，只在 Windows 目标上链接；Linux 测试构建不受影响。

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.res");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let res = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("assets")
            .join("icon.res");
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}

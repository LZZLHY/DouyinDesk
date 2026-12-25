//! Build-time only. Ship the checked EXE, never this tool or any browser data.
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const EXE: &str = "DouyinDesk.exe";
const SUM: &str = "DouyinDesk.exe.sha256";

fn hash(path: &Path) -> io::Result<String> {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(fs::read(path)?) {
        write!(text, "{byte:02x}").expect("formatting into a String");
    }
    Ok(text)
}

fn check(exe: &Path) -> io::Result<()> {
    let result = Command::new(exe)
        .arg("--check-integrity")
        .current_dir(exe.parent().unwrap())
        .status()?;
    match result.code() {
        Some(0) => Ok(()),
        Some(20) => Err(io::Error::other(
            "发行目录继承了低完整性标签，请将 DOUYIN_DESK_RELEASE_DIR 设置到普通用户目录",
        )),
        Some(21) => Err(io::Error::other("无法读取候选程序的完整性级别")),
        Some(22) => Err(io::Error::other("请使用普通权限终端构建和验证应用")),
        _ => Err(io::Error::other(format!(
            "发行程序自检失败，退出状态 {result}"
        ))),
    }
}

fn managed_install(dir: &Path) -> io::Result<Option<String>> {
    let exe = dir.join(EXE);
    let sum = dir.join(SUM);
    if !exe.try_exists()? && !sum.try_exists()? {
        return Ok(None);
    }
    if exe.symlink_metadata()?.is_file() && sum.symlink_metadata()?.is_file() {
        let digest = hash(&exe)?;
        if fs::read_to_string(&sum)?.trim() == format!("{digest} *{EXE}") {
            return Ok(Some(digest));
        }
    }
    Err(io::Error::other(
        "目录中有无法核实的旧文件，请选择新的发行目录",
    ))
}

fn package(source: &Path, dir: &Path) -> io::Result<()> {
    let exe = dir.join(EXE);
    let sum = dir.join(SUM);
    if source == exe {
        return Err(io::Error::other("请单独指定发行目录"));
    }
    fs::create_dir_all(dir)?;
    let expected = hash(source)?;
    let prior = managed_install(dir)?;
    if prior.as_ref() == Some(&expected) {
        check(&exe)?;
    } else {
        // Staging beneath the destination tests its inherited Windows label.
        // Never relabel a user directory, mark code trusted or request elevation.
        let temp = tempfile::Builder::new()
            .prefix("desk-stage-")
            .tempdir_in(dir)?;
        let staged = temp.path().join(EXE);
        let staged_sum = temp.path().join(SUM);
        fs::copy(source, &staged)?;
        if hash(&staged)? != expected {
            return Err(io::Error::other("复制后程序内容不一致"));
        }
        check(&staged)?;
        fs::write(&staged_sum, format!("{expected} *{EXE}\n"))?;
        let backup = temp.path().join("previous.exe");
        if prior.is_some() {
            fs::copy(&exe, &backup)?;
        }
        fs::rename(&staged, &exe)?;
        let verified = (|| {
            if hash(&exe)? != expected {
                return Err(io::Error::other("最终文件校验失败"));
            }
            check(&exe)?;
            fs::rename(&staged_sum, &sum)
        })();
        if let Err(error) = verified {
            // A failed update must never leave the previous build inaccessible.
            if prior.is_some() {
                if fs::rename(&backup, &exe).is_err() {
                    let recovery = temp.keep();
                    return Err(io::Error::other(format!(
                        "{error}，旧版保留在 {}",
                        recovery.display()
                    )));
                }
            } else {
                fs::remove_file(&exe)?;
            }
            return Err(error);
        }
    }
    println!(
        "DouyinDesk {} (Medium) {}",
        env!("CARGO_PKG_VERSION"),
        exe.display()
    );
    println!("SHA256 {expected}");
    Ok(())
}

fn main() -> io::Result<()> {
    let tool = env::current_exe()?;
    let build = tool
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| io::Error::other("找不到 Cargo 构建目录"))?;
    let target = match env::var_os("DOUYIN_DESK_RELEASE_DIR").filter(|v| !v.is_empty()) {
        Some(path) => std::path::absolute(PathBuf::from(path))?,
        None => dirs::data_local_dir()
            .ok_or_else(|| io::Error::other("请指定 DOUYIN_DESK_RELEASE_DIR"))?
            .join("DouyinDeskBuilds")
            .join(env!("CARGO_PKG_VERSION")),
    };
    package(&build.join(EXE), &target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_foreign_or_changed_output() {
        let root = env::current_exe().unwrap();
        let temp = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
        let dir = temp.path();
        assert_eq!(managed_install(dir).unwrap(), None);
        let exe = dir.join(EXE);
        fs::write(&exe, "v1").unwrap();
        assert!(managed_install(dir).is_err());
        let digest = hash(&exe).unwrap();
        fs::write(dir.join(SUM), format!("{digest} *{EXE}\n")).unwrap();
        assert_eq!(managed_install(dir).unwrap(), Some(digest));
        fs::write(&exe, "changed").unwrap();
        assert!(managed_install(dir).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"changed");
    }
}

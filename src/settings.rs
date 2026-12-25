//! Local preferences only. WebView2 owns the original profile and its cookies.
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const DATA_VAR: &str = "DOUYIN_DESK_DATA_DIR";
const DOWNLOAD_VAR: &str = "DOUYIN_DESK_DOWNLOAD_DIR";

#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Settings {
    pub download_dir: Option<PathBuf>,
}

impl Settings {
    pub fn load(data: &Path) -> io::Result<Self> {
        let bytes = match fs::read(data.join("settings.json")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let settings: Self = serde_json::from_slice(&bytes)?;
        if settings
            .download_dir
            .as_deref()
            .is_some_and(|p| !p.is_absolute())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "下载路径不是绝对路径",
            ));
        }
        Ok(settings)
    }

    pub fn save(&self, data: &Path) -> io::Result<()> {
        let mut temp = NamedTempFile::new_in(data)?;
        serde_json::to_writer_pretty(&mut temp, self)?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        temp.persist(data.join("settings.json"))?;
        Ok(())
    }
}

fn env_dir(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

pub fn data_dir() -> io::Result<PathBuf> {
    if let Some(path) = env_dir(DATA_VAR) {
        return prepare_profile(path);
    }
    if env::args_os().skip(1).any(|arg| arg == "--portable") {
        let exe = env::current_exe()?;
        return prepare_profile(
            exe.parent()
                .ok_or_else(|| io::Error::other("无法定位便携数据目录"))?
                .join("DouyinDeskPortable"),
        );
    }
    let standard = dirs::data_local_dir().map(|p| p.join("DouyinDesk"));
    let portable = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("DouyinDeskData")));
    let mut paths: Vec<_> = standard.into_iter().chain(portable).collect();
    // Keep an existing fallback profile even if LocalAppData later becomes writable.
    paths.sort_by_key(|dir| !dir.join("WebView2").is_dir());
    for path in paths {
        let existing = path.join("WebView2").is_dir();
        match prepare_profile(path) {
            Ok(dir) => return Ok(dir),
            Err(err) if existing => return Err(err),
            Err(_) => continue,
        }
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "没有可写的应用数据目录",
    ))
}

fn prepare_profile(path: PathBuf) -> io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    fs::create_dir_all(path.join("WebView2"))?;
    check_directory(&path)?;
    check_directory(&path.join("WebView2"))?;
    Ok(path)
}

pub fn download_override() -> Option<PathBuf> {
    env_dir(DOWNLOAD_VAR).map(|path| std::path::absolute(&path).unwrap_or(path))
}

// The download worker and directory check use exactly the same filename pattern and
// access flags. The MP4 preflight reuses this handle for bounded index reads.
pub fn part_file(dir: &Path) -> io::Result<NamedTempFile> {
    // tempfile wraps io::Error in its own path error and loses raw_os_error().
    // Capture the last OS code inside the exclusive-create callback.
    let mut code = None;
    let result = tempfile::Builder::new()
        .prefix("DouyinDesk-")
        .suffix(".part")
        .rand_bytes(12)
        .make_in(dir, |path| {
            fs::OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .open(path)
                .inspect_err(|e| code = e.raw_os_error())
        });
    result.map_err(|error| code.map(io::Error::from_raw_os_error).unwrap_or(error))
}

pub(crate) fn check_directory(dir: &Path) -> io::Result<()> {
    if !dir.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "需要完整的文件夹路径",
        ));
    }
    if !fs::metadata(dir)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "选择的路径不是文件夹",
        ));
    }
    let mut part = part_file(dir)?;
    part.write_all(b"DouyinDesk")?;
    part.flush()?;
    part.close()
}

pub fn describe_error(error: &io::Error) -> String {
    let code = error.raw_os_error();
    if error.kind() == io::ErrorKind::PermissionDenied && crate::runtime::low() {
        return format!(
            "{}（错误 {}）",
            crate::runtime::LOW_MESSAGE,
            code.unwrap_or(5)
        );
    }
    let reason = match (code, error.kind()) {
        (Some(5), _) | (_, io::ErrorKind::PermissionDenied) => "Windows 拒绝此应用写入",
        (Some(2 | 3 | 15 | 21 | 53 | 67), _) | (_, io::ErrorKind::NotFound) => {
            "文件夹不存在或设备未连接"
        }
        (Some(19), _) | (_, io::ErrorKind::ReadOnlyFilesystem) => "磁盘受写保护",
        (Some(32 | 33), _) => "文件被其他程序占用",
        (Some(39 | 112), _) | (_, io::ErrorKind::StorageFull) => "磁盘剩余空间不足",
        (Some(206), _) => "路径过长，请选择较短的路径",
        (_, io::ErrorKind::NotADirectory) => "所选路径不是文件夹",
        (_, io::ErrorKind::InvalidInput) => "文件夹路径无效",
        _ => return error.to_string(),
    };
    code.map_or_else(|| reason.into(), |n| format!("{reason}（错误 {n}）"))
}

#[derive(Debug)]
pub struct FolderProblem {
    pub path: PathBuf,
    pub reason: String,
    pub alternative: Option<PathBuf>,
}

pub fn app_downloads(data: &Path) -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join("downloads")))
        .unwrap_or_else(|| data.join("Downloads"))
}

pub fn pasted_path(value: &str) -> Result<PathBuf, &'static str> {
    let value = value.trim();
    let path = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value);
    if !Path::new(path).is_absolute() || path.chars().any(char::is_control) {
        return Err("请粘贴已有文件夹的完整路径，例如 D:\\视频");
    }
    if path.starts_with(r"\\.\") || path.starts_with(r"\\?\") {
        return Err("请使用常规的文件夹路径");
    }
    std::path::absolute(path).map_err(|_| "无法识别这个文件夹路径")
}

// This never creates missing directories during startup or while testing a saved path.
// Only create a new directory after the user explicitly picks an app-provided location.
pub fn validate_destination(
    path: &Path,
    create: bool,
    current: Option<&Path>,
    data: &Path,
) -> Result<(), FolderProblem> {
    let check = |p: &Path| -> io::Result<()> {
        if create && p.is_absolute() && !p.try_exists()? {
            fs::create_dir(p)?;
        }
        check_directory(p)
    };
    check(path).map_err(|err| {
        let alternative = current
            .into_iter()
            .map(Path::to_path_buf)
            .chain([app_downloads(data), data.join("Downloads")])
            .find(|alt| {
                if alt == path {
                    return false;
                }
                match alt.try_exists() {
                    Ok(true) => check_directory(alt).is_ok(),
                    Ok(false) if Some(alt.as_path()) != current => alt
                        .parent()
                        .is_some_and(|parent| check_directory(parent).is_ok()),
                    _ => false,
                }
            });
        FolderProblem {
            path: path.to_path_buf(),
            reason: describe_error(&err),
            alternative,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_does_not_select_or_create_a_download_directory() {
        let data = crate::test_dir();
        assert_eq!(Settings::load(data.path()).unwrap(), Settings::default());
        assert_eq!(fs::read_dir(data.path()).unwrap().count(), 0);
        assert!(check_directory(&data.path().join("missing")).is_err());
        assert!(!data.path().join("missing").exists());
    }

    #[test]
    fn preferences_round_trip_and_do_not_touch_user_files() {
        let data = crate::test_dir();
        let dir = data.path().join("我的 视频");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(".write-test"), "user data").unwrap();
        check_directory(&dir).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(".write-test")).unwrap(),
            "user data"
        );
        let mut prefs = Settings {
            download_dir: Some(dir),
        };
        prefs.save(data.path()).unwrap();
        assert_eq!(Settings::load(data.path()).unwrap(), prefs);
        prefs.download_dir = Some(data.path().to_owned());
        prefs.save(data.path()).unwrap();
        assert_eq!(Settings::load(data.path()).unwrap(), prefs);
        assert_eq!(fs::read_dir(data.path()).unwrap().count(), 2);
    }

    #[test]
    fn invalid_preferences_are_not_silently_used() {
        let data = crate::test_dir();
        for bad in [r#"{"download_dir":"relative"}"#, "bad json"] {
            fs::write(data.path().join("settings.json"), bad).unwrap();
            assert!(Settings::load(data.path()).is_err());
        }
    }

    #[test]
    fn paths_from_explorer_and_access_errors() {
        let dir = crate::test_dir();
        let quoted = format!("  \"{}\" ", dir.path().display());
        assert_eq!(pasted_path(&quoted).unwrap(), dir.path());
        assert!(pasted_path("relative").is_err());
        assert!(pasted_path("").is_err());
        assert!(pasted_path(r"\\.\PhysicalDrive0").is_err());
        assert!(describe_error(&io::Error::from_raw_os_error(5)).contains("错误 5"));
        assert!(describe_error(&io::Error::from_raw_os_error(112)).contains("空间不足"));
    }

    #[test]
    fn failed_selection_keeps_existing_settings_and_suggests_previous_directory() {
        let data = crate::test_dir();
        let good = data.path().join("自定义 存放位置");
        let bad = data.path().join("missing");
        validate_destination(&good, true, None, data.path()).unwrap();
        let prefs = Settings {
            download_dir: Some(good.clone()),
        };
        prefs.save(data.path()).unwrap();
        let problem = validate_destination(&bad, false, Some(&good), data.path()).unwrap_err();
        assert_eq!(problem.alternative.as_deref(), Some(good.as_path()));
        assert_eq!(problem.path, bad);
        assert!(!bad.exists());
        assert_eq!(Settings::load(data.path()).unwrap(), prefs);
        assert_eq!(fs::read_dir(&good).unwrap().count(), 0);
        fs::write(&bad, "user file").unwrap();
        let problem = validate_destination(&bad, false, Some(&good), data.path()).unwrap_err();
        assert!(problem.reason.contains("不是文件夹"));
        assert_eq!(fs::read_to_string(&bad).unwrap(), "user file");
    }

    #[test]
    fn real_download_file_is_exclusive_and_removed_on_cancel() {
        let dir = crate::test_dir();
        let mut a = part_file(dir.path()).unwrap();
        let b = part_file(dir.path()).unwrap();
        assert_ne!(a.path(), b.path());
        assert_eq!(a.path().extension().unwrap(), "part");
        a.write_all(b"1234ftypisom").unwrap();
        drop(a);
        drop(b);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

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

// Never truncate a pre-existing file, or recreate a disappeared removable drive.
pub fn check_directory(dir: &Path) -> io::Result<()> {
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "文件夹不存在"));
    }
    NamedTempFile::new_in(dir)?.close()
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
}

//! Versioned local preferences and recent jobs. No candidates, cookies, page
//! query strings, media URLs or authentication data are serializable here.
use crate::{
    clip,
    navigation::valid_id,
    quality::{DownloadRequest, Export, Mode, Variant},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

pub const HISTORY: usize = 300;
pub const TEMPLATE: &str = "{作者} - {标题} [{作品ID}]";
pub const TEMPLATES: [&str; 4] = [
    TEMPLATE,
    "{发布时间} {标题} [{作品ID}]",
    "{标题} · {分辨率} [{作品ID}]",
    "{作者}_{作品ID}_{分辨率}_{帧率}_{编码}",
];

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    Dark,
    Light,
    System,
}
impl Appearance {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "深色",
            Self::Light => "浅色",
            Self::System => "跟随系统",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub mode: Mode,
    pub strict: bool,
    pub by_author: bool,
    pub template: String,
    pub history: bool,
    pub resume: bool,
    pub save_cover: bool,
    pub save_text: bool,
    pub save_json: bool,
    pub notify: bool,
    pub tray: bool,
    pub software_rendering: bool,
    pub appearance: Appearance,
    pub workers: usize,
    pub limit: u32,
    pub width: u32,
    pub height: u32,
    pub window_layout: u8,
    pub position: Option<(i32, i32)>,
    pub maximized: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Best,
            strict: false,
            by_author: false,
            template: TEMPLATE.into(),
            history: true,
            resume: true,
            save_cover: false,
            save_text: false,
            save_json: false,
            notify: false,
            tray: false,
            software_rendering: false,
            appearance: Appearance::Dark,
            workers: 3,
            limit: 0,
            width: 0,
            height: 0,
            window_layout: 0,
            position: None,
            maximized: false,
        }
    }
}
impl Options {
    pub fn normalize(&mut self) {
        self.workers = self.workers.clamp(1, 5);
        self.limit = self.limit.min(100);
        if !crate::naming::valid_template(&self.template) {
            self.template = TEMPLATE.to_string();
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub mode: Mode,
    pub strict: bool,
    pub variant: Option<Variant>,
    pub export: Export,
    pub by_author: bool,
    pub template: String,
    pub save_cover: bool,
    pub save_text: bool,
    pub save_json: bool,
    pub limit: u32,
    pub resume: bool,
}
impl Plan {
    pub fn new(options: &Options) -> Self {
        Self {
            mode: options.mode,
            strict: options.strict,
            variant: None,
            export: Export::Work,
            by_author: options.by_author,
            template: options.template.clone(),
            save_cover: options.save_cover,
            save_text: options.save_text,
            save_json: options.save_json,
            limit: options.limit,
            resume: options.resume,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub id: String,
    pub title: String,
    pub author: String,
    pub duration: u64,
    pub published: Option<u64>,
    pub photos: usize,
    pub dir: PathBuf,
    pub file: Option<PathBuf>,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    pub saved_at: u64,
    pub bytes: u64,
    pub plan: Plan,
    pub recovery: String,
}
impl Record {
    pub fn request(&self) -> DownloadRequest {
        DownloadRequest {
            aweme_id: self.id.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            duration: self.duration,
            published: self.published,
            images: vec![Vec::new(); self.photos.min(60)],
            ..Default::default()
        }
    }
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && self.id != "0"
            && self.dir.is_absolute()
            && self.photos <= 60
            && self.plan.limit <= 100
            && (self.plan.template.is_empty() || crate::naming::valid_template(&self.plan.template))
            && match &self.file {
                Some(p) => {
                    p.is_absolute()
                        && p.starts_with(&self.dir)
                        && !p
                            .components()
                            .any(|c| matches!(c, std::path::Component::ParentDir))
                        && (self.photos != 0 || safe_file(p))
                }
                None => valid_recovery(&self.recovery),
            }
    }
}
pub fn safe_file(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("mp4" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "txt" | "json")
    )
}
pub fn valid_recovery(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn key() -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    format!(
        "{stamp:016x}{:08x}{:08x}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed) as u32
    )
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub options: Options,
    pub records: Vec<Record>,
}
impl Library {
    pub fn load(data: &Path) -> io::Result<Self> {
        let path = data.join("library-v1.json");
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        if file.metadata()?.len() > 8 * 1024 * 1024 {
            return Err(io::Error::other("本地记录文件过大"));
        }
        let mut result: Self = serde_json::from_reader(io::BufReader::new(file))?;
        result.options.normalize();
        let mut keys = std::collections::HashSet::new();
        result.records.retain(|r| {
            r.valid()
                && if r.file.is_some() {
                    result.options.history
                } else {
                    result.options.resume && keys.insert(r.recovery.clone())
                }
        });
        for record in &mut result.records {
            record.title = clip(&record.title, 500);
            record.author = clip(&record.author, 100);
            record.detail = clip(&record.detail, 240);
            record.warning = record.warning.as_deref().map(|s| clip(s, 160));
        }
        result.records.truncate(HISTORY + 12);
        Ok(result)
    }
}

pub fn save_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent().ok_or_else(|| io::Error::other("无效路径"))?,
    )?;
    let bytes = serde_json::to_vec(value)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// One history owner per profile. Other windows can download without
/// replacing the first instance's history or sharing resumable state.
pub fn acquire(data: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(data.join("history.lock"))
}

// A single coalescing writer prevents old snapshots racing a history clear.
// Shutdown joins this thread so the last state is durable before WebView exits.
pub struct Writer {
    _guard: fs::File,
    current: Arc<Mutex<Option<Library>>>,
    sender: Option<mpsc::SyncSender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Writer {
    pub fn new(data: &Path, tx: smol::channel::Sender<crate::AppEvent>, guard: fs::File) -> Self {
        let path = data.join("library-v1.json");
        let current = Arc::new(Mutex::new(None::<Library>));
        let pending = current.clone();
        let (sender, rx) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("local-history".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    // Coalesce a burst of completions or filter changes into one durable write.
                    let _ = rx.recv_timeout(std::time::Duration::from_millis(45));
                    let snapshot = pending.lock().ok().and_then(|mut slot| slot.take());
                    if snapshot.is_some_and(|v| save_json(&path, &v).is_err()) {
                        let _ = tx.try_send(crate::AppEvent::LibraryError);
                    }
                }
            })
            .ok();
        Self {
            _guard: guard,
            current,
            sender: Some(sender),
            thread,
        }
    }
    pub fn store(&self, snapshot: Library) -> bool {
        let Ok(mut slot) = self.current.lock() else {
            return false;
        };
        *slot = Some(snapshot);
        self.sender.as_ref().is_some_and(|sender| {
            !matches!(
                sender.try_send(()),
                Err(mpsc::TrySendError::Disconnected(_))
            )
        })
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latest_snapshot_wins_and_never_contains_media_urls() {
        let data = crate::test_dir();
        let (tx, _rx) = smol::channel::unbounded();
        let w = Writer::new(data.path(), tx, acquire(data.path()).unwrap());
        assert!(acquire(data.path()).is_err());
        for i in 0..40 {
            assert!(w.store(Library {
                options: Options {
                    width: i,
                    ..Default::default()
                },
                records: vec![]
            }));
        }
        drop(w);
        assert!(acquire(data.path()).is_ok());
        let v = Library::load(data.path()).unwrap();
        assert_eq!(v.options.width, 39);
        assert!(!fs::read_to_string(data.path().join("library-v1.json"))
            .unwrap()
            .contains("urls"));
    }
    #[test]
    fn rejects_unsafe_paths_and_bad_records() {
        let dir = crate::test_dir();
        let mut r = Record {
            id: "100".into(),
            dir: dir.path().to_path_buf(),
            recovery: key(),
            ..Default::default()
        };
        assert!(r.valid());
        r.file = Some(r.dir.join("a.exe"));
        assert!(!r.valid());
        r.file = Some(r.dir.join("..").join("a.mp4"));
        assert!(!r.valid());
        r.file = Some(r.dir.join("a.mp4"));
        assert!(r.valid());
    }
}

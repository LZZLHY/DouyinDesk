//! Resumable checkpoints contain no network addresses or opaque server tokens.
//! Recovery verifies the original Windows file identity and hashes the saved
//! prefix. A Range body is appended only when every representation check agrees.
use crate::{library, settings};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION},
};

const STEP: u64 = 8 * 1024 * 1024;
const FIRST_STEP: u64 = 256 * 1024;
const MAX_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub(crate) struct Identity {
    volume: u32,
    index: u64,
    created: u64,
}
pub(crate) fn identity(file: &File) -> Option<Identity> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: query an open, borrowed file handle into a stack-owned buffer.
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info).ok()?;
    }
    if info.nNumberOfLinks != 1 || info.dwFileAttributes & 0x400 != 0 {
        return None;
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    let created = (u64::from(info.ftCreationTime.dwHighDateTime) << 32)
        | u64::from(info.ftCreationTime.dwLowDateTime);
    if index == 0 || created == 0 {
        return None;
    }
    Some(Identity {
        volume: info.dwVolumeSerialNumber,
        index,
        created,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Representation {
    pub total: u64,
    fingerprint: [u8; 32],
}
impl Representation {
    pub fn from_headers(url: &str, etag: Option<&str>, total: Option<u64>) -> Option<Self> {
        let etag = etag?.trim();
        if !(3..=256).contains(&etag.len())
            || !etag.starts_with('"')
            || !etag.ends_with('"')
            || etag[1..etag.len() - 1]
                .chars()
                .any(|c| c.is_control() || c == '"')
        {
            return None;
        }
        let mut resource = url::Url::parse(url).ok()?;
        resource.set_query(None);
        resource.set_fragment(None);
        let total = total.filter(|n| *n >= 16 && *n <= crate::download::MAX_TOTAL_BYTES)?;
        let fingerprint = Sha256::digest(format!("{resource}\n{etag}").as_bytes()).into();
        Some(Self { total, fingerprint })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Checkpoint {
    filename: String,
    identity: Identity,
    representation: Representation,
    offset: u64,
    digest: [u8; 32],
}

fn receipt(data: &Path, key: &str) -> Option<PathBuf> {
    (data.is_absolute() && library::valid_recovery(key))
        .then(|| data.join("checkpoints").join(format!("{key}.json")))
}
fn owned(dir: &Path, receipt: &Path) -> Option<(Checkpoint, PathBuf, File)> {
    if fs::metadata(receipt).ok()?.len() > 4096 {
        return None;
    }
    let cp: Checkpoint = serde_json::from_slice(&fs::read(receipt).ok()?).ok()?;
    if cp.offset > cp.representation.total
        || cp.representation.total > crate::download::MAX_TOTAL_BYTES
    {
        return None;
    }
    let (path, file) = reopen_part(dir, &cp.filename, &cp.identity)?;
    Some((cp, path, file))
}

pub(crate) fn reopen_part(
    dir: &Path,
    filename: &str,
    expected: &Identity,
) -> Option<(PathBuf, File)> {
    let random = filename
        .strip_prefix("DouyinDesk-")?
        .strip_suffix(".part")?;
    if random.len() != 12
        || !random.bytes().all(|c| c.is_ascii_alphanumeric())
        || !dir.is_absolute()
    {
        return None;
    }
    let path = dir.join(filename);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(0x00200000) // FILE_FLAG_OPEN_REPARSE_POINT
        .share_mode(1 | 4) // prevent other writers while verifying ownership
        .open(&path)
        .ok()?;
    if &identity(&file)? != expected {
        return None;
    }
    Some((path, file))
}
pub fn discard(data: &Path, key: &str, dir: &Path) {
    crate::album::discard(data, key, dir);
    if let Some(path) = receipt(data, key) {
        if let Some((_, part, file)) = owned(dir, &path) {
            let _ = fs::remove_file(part);
            drop(file);
        }
        let _ = fs::remove_file(path);
    }
}
pub struct Partial {
    pub file: NamedTempFile,
    pub bytes: u64,
    #[cfg(test)]
    pub writes: usize,
    receipt: Option<PathBuf>,
    checkpoint: Option<Checkpoint>,
    digest: Sha256,
    recorded: std::time::Instant,
}

impl Partial {
    pub fn new(dir: &Path, data: &Path, key: &str, enabled: bool) -> io::Result<Self> {
        Self::open_with_progress(dir, data, key, enabled, |_, _| Ok(()))
    }
    pub fn open_with_progress(
        dir: &Path,
        data: &Path,
        key: &str,
        enabled: bool,
        mut update: impl FnMut(u64, u64) -> io::Result<()>,
    ) -> io::Result<Self> {
        let path = receipt(data, key);
        if let Some(ref p) = path {
            if let Some((cp, part, mut file)) = owned(dir, p) {
                let mut hash = Sha256::new();
                let mut n = 0u64;
                let mut reader = Read::by_ref(&mut file).take(cp.offset);
                let mut buf = vec![0u8; 128 * 1024];
                loop {
                    update(n, cp.offset)?;
                    let read = reader.read(&mut buf)?;
                    if read == 0 {
                        break;
                    }
                    hash.update(&buf[..read]);
                    n += read as u64;
                }
                if enabled
                    && n > 0
                    && n == cp.offset
                    && n < cp.representation.total
                    && hash.clone().finalize().as_slice() == cp.digest
                {
                    file.set_len(n)?;
                    file.seek(SeekFrom::Start(n))?;
                    return Ok(Self {
                        file: NamedTempFile::from_parts(file, TempPath::try_from_path(part)?),
                        bytes: n,
                        #[cfg(test)]
                        writes: 0,
                        receipt: path,
                        checkpoint: Some(cp),
                        digest: hash,
                        recorded: std::time::Instant::now(),
                    });
                }
                let _ = fs::remove_file(part);
            }
            let _ = fs::remove_file(p);
        }
        Ok(Self {
            file: settings::part_file(dir)?,
            bytes: 0,
            #[cfg(test)]
            writes: 0,
            receipt: if enabled { path } else { None },
            checkpoint: None,
            digest: Sha256::new(),
            recorded: std::time::Instant::now(),
        })
    }
    pub fn matches(&self, rep: &Representation) -> bool {
        self.checkpoint
            .as_ref()
            .is_some_and(|c| c.representation == *rep)
    }
    pub fn range(&self) -> Option<(u64, u64)> {
        self.checkpoint
            .as_ref()
            .filter(|c| self.bytes > 0 && self.bytes < c.representation.total)
            .map(|c| (self.bytes, c.representation.total))
    }
    pub fn reset(&mut self, rep: Option<Representation>) -> io::Result<()> {
        self.clear();
        self.file.as_file_mut().set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.bytes = 0;
        self.digest = Sha256::new();
        self.checkpoint = None;
        if let (Some(path), Some(representation), Some(identity)) =
            (&self.receipt, rep, identity(self.file.as_file()))
        {
            if path
                .parent()
                .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
            {
                self.checkpoint = Some(Checkpoint {
                    filename: self
                        .file
                        .path()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    identity,
                    representation,
                    offset: 0,
                    digest: [0; 32],
                });
                self.sync();
            }
        }
        Ok(())
    }
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        #[cfg(test)]
        {
            self.writes += 1;
        }
        self.bytes += bytes.len() as u64;
        if let Some(cp) = &self.checkpoint {
            self.digest.update(bytes);
            if self.bytes < cp.representation.total
                && ((cp.offset == 0 && self.bytes >= FIRST_STEP)
                    || self.bytes.saturating_sub(cp.offset) >= STEP
                    || self.recorded.elapsed() >= MAX_INTERVAL)
            {
                self.sync();
            }
        }
        Ok(())
    }
    fn sync(&mut self) -> bool {
        if let (Some(path), Some(cp)) = (&self.receipt, &mut self.checkpoint) {
            cp.digest = self.digest.clone().finalize().into();
            cp.offset = self.bytes;
            if library::save_json(path, cp).is_ok() {
                self.recorded = std::time::Instant::now();
                return true;
            }
            self.checkpoint = None;
            let _ = fs::remove_file(path);
        }
        false
    }
    pub fn clear(&self) {
        if let Some(path) = &self.receipt {
            let _ = fs::remove_file(path);
        }
    }
    pub fn park(mut self) -> bool {
        if self.range().is_some() && self.file.as_file().sync_data().is_ok() && self.sync() {
            return self.file.keep().is_ok();
        }
        self.clear();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rep() -> Representation {
        Representation::from_headers(
            "https://v.douyinvod.com/file?private=1",
            Some("\"stable\""),
            Some(200),
        )
        .unwrap()
    }
    #[test]
    fn requires_strong_etag_and_same_file() {
        for tag in [None, Some(""), Some("W/\"weak\""), Some("abc")] {
            assert!(
                Representation::from_headers("https://v.douyinvod.com/file", tag, Some(100))
                    .is_none()
            );
        }
        assert_eq!(
            rep(),
            Representation::from_headers(
                "https://v.douyinvod.com/file?new=2",
                Some("\"stable\""),
                Some(200)
            )
            .unwrap()
        );
        assert_ne!(
            rep(),
            Representation::from_headers(
                "https://v.douyinvod.com/b",
                Some("\"stable\""),
                Some(200)
            )
            .unwrap()
        );
    }

    #[test]
    fn resumes_verified_prefix_but_never_reuses_changed_data() {
        let tmp = crate::test_dir();
        let dir = tmp.path();
        let key = library::key();
        let mut partial = Partial::new(dir, dir, &key, true).unwrap();
        partial.reset(Some(rep())).unwrap();
        partial.write(&[50; 80]).unwrap();
        let path = partial.file.path().to_owned();
        assert!(partial.park());
        let contents = fs::read_to_string(receipt(dir, &key).unwrap()).unwrap();
        assert!(!contents.contains("private") && !contents.contains("stable"));
        let partial = Partial::new(dir, dir, &key, true).unwrap();
        assert_eq!(partial.range(), Some((80, 200)));
        assert!(partial.matches(&rep()));
        assert!(partial.park());
        fs::write(&path, [51; 80]).unwrap();
        let partial = Partial::new(dir, dir, &key, true).unwrap();
        assert_eq!(partial.bytes, 0);
        assert_ne!(path, partial.file.path());
    }

    #[test]
    fn never_removes_an_unrelated_replacement() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let key = library::key();
        let mut p = Partial::new(d, d, &key, true).unwrap();
        p.reset(Some(rep())).unwrap();
        p.write(&[10; 48]).unwrap();
        let path = p.file.path().to_owned();
        assert!(p.park());
        fs::rename(&path, d.join("original")).unwrap();
        fs::write(&path, "replacement").unwrap();
        discard(d, &key, d);
        assert_eq!(fs::read_to_string(path).unwrap(), "replacement");
    }

    #[test]
    fn keeps_the_first_small_checkpoint_and_trims_a_later_uncommitted_tail() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let key = library::key();
        let mut partial = Partial::new(d, d, &key, true).unwrap();
        let resource = Representation::from_headers(
            "https://v.douyinvod.com/media",
            Some("\"small\""),
            Some(FIRST_STEP * 2),
        )
        .unwrap();
        partial.reset(Some(resource)).unwrap();
        partial.write(&vec![42; FIRST_STEP as usize]).unwrap();
        partial.write(&[11; 1024]).unwrap();
        // Simulate process termination after the last atomic receipt.
        let (file, _) = partial.file.keep().unwrap();
        drop(file);
        let restored = Partial::new(d, d, &key, true).unwrap();
        assert_eq!(restored.range(), Some((FIRST_STEP, FIRST_STEP * 2)));
        assert_eq!(
            restored.file.as_file().metadata().unwrap().len(),
            FIRST_STEP
        );
        restored.clear();
    }
    #[test]
    fn slow_transfer_flushes_by_time_even_below_a_megabyte() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let key = library::key();
        let mut part = Partial::new(d, d, &key, true).unwrap();
        part.reset(Some(rep())).unwrap();
        part.recorded = std::time::Instant::now() - MAX_INTERVAL;
        part.write(&[5; 76]).unwrap();
        let cp: Checkpoint =
            serde_json::from_slice(&fs::read(receipt(d, &key).unwrap()).unwrap()).unwrap();
        assert_eq!(cp.offset, 76);
        part.clear();
    }

    #[test]
    fn interrupting_prefix_verification_keeps_the_only_checkpoint_intact() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let key = library::key();
        let mut part = Partial::new(d, d, &key, true).unwrap();
        part.reset(Some(rep())).unwrap();
        part.write(&[8; 127]).unwrap();
        assert!(part.park());
        let a = Partial::open_with_progress(d, d, &key, true, |_, _| {
            Err(io::ErrorKind::Interrupted.into())
        });
        assert_eq!(a.err().unwrap().kind(), io::ErrorKind::Interrupted);
        let restored = Partial::new(d, d, &key, true).unwrap();
        assert_eq!(restored.bytes, 127);
        restored.clear();
    }
}

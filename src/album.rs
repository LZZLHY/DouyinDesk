//! Recoverable, ordered gallery staging. The receipt only stores private part
//! basenames, file identities and digests. Never enumerate or delete arbitrary
//! files in the user's destination when cancelling or reclaiming a gallery.
use crate::{
    artwork::Picture,
    library,
    network::{Kind, Problem, Result, Signal},
    quality::DownloadRequest,
    resume::{identity, reopen_part, Identity},
    settings,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    filename: String,
    identity: Option<Identity>,
    ext: String,
    len: u64,
    digest: [u8; 32],
}
#[derive(Debug, Serialize, Deserialize)]
struct Checkpoint {
    work: String,
    sequence: [u8; 32],
    entries: Vec<Entry>,
}
pub struct Album {
    receipt: Option<PathBuf>,
    checkpoint: Checkpoint,
    files: Vec<NamedTempFile>,
    target: PathBuf,
    total: u64,
}

fn receipt(data: &Path, key: &str) -> Option<PathBuf> {
    (data.is_absolute() && library::valid_recovery(key))
        .then(|| data.join("checkpoints").join(format!("{key}.album.json")))
}
fn load(path: &Path) -> Option<Checkpoint> {
    let file = fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > 96 * 1024 {
        return None;
    }
    let cp: Checkpoint = serde_json::from_reader(file.take(96 * 1024)).ok()?;
    (cp.entries.len() <= 60).then_some(cp)
}
fn reclaim(dir: &Path, entry: &Entry) -> Option<NamedTempFile> {
    let (path, file) = reopen_part(dir, &entry.filename, entry.identity.as_ref()?)?;
    Some(NamedTempFile::from_parts(
        file,
        TempPath::try_from_path(path).ok()?,
    ))
}
pub fn discard(data: &Path, key: &str, dir: &Path) {
    if let Some(path) = receipt(data, key) {
        if let Some(cp) = load(&path) {
            for entry in cp.entries {
                drop(reclaim(dir, &entry));
            }
        }
        let _ = fs::remove_file(path);
    }
}
fn sequence(request: &DownloadRequest) -> [u8; 32] {
    let mut hash = Sha256::new();
    // Keep order, boundaries and signed query strings in the comparison,
    // never in the serialized receipt. A changed resource list is reloaded.
    for group in &request.images {
        hash.update((group.len() as u64).to_le_bytes());
        for url in group {
            hash.update((url.len() as u64).to_le_bytes());
            hash.update(url.as_bytes());
        }
    }
    hash.finalize().into()
}

impl Album {
    pub fn open(data: &Path, key: &str, dir: &Path, enabled: bool, work: &DownloadRequest) -> Self {
        let path = receipt(data, key);
        let checkpoint = Checkpoint {
            work: work.aweme_id.clone(),
            sequence: sequence(work),
            entries: vec![],
        };
        let mut gallery = Self {
            receipt: enabled.then(|| path.clone()).flatten(),
            checkpoint,
            files: Vec::new(),
            target: dir.to_owned(),
            total: 0,
        };
        let Some(path) = path else {
            return gallery;
        };
        let Some(old) = load(&path) else {
            return gallery;
        };
        let mut valid = enabled
            && old.work == work.aweme_id
            && old.sequence == gallery.checkpoint.sequence
            && old.entries.len() <= work.images.len();
        let mut buf = vec![0u8; 64 * 1024];
        for entry in old.entries {
            let Some(mut file) = reclaim(dir, &entry) else {
                valid = false;
                continue;
            };
            if !valid {
                continue;
            }
            if !matches!(entry.ext.as_str(), "png" | "jpg" | "gif" | "webp")
                || !(1..=32_000_000).contains(&entry.len)
                || file
                    .as_file()
                    .metadata()
                    .ok()
                    .is_none_or(|m| m.len() != entry.len)
            {
                valid = false;
                continue;
            }
            let mut digest = Sha256::new();
            loop {
                match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => digest.update(&buf[..n]),
                    Err(_) => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid || digest.finalize().as_slice() != entry.digest {
                valid = false;
                continue;
            }
            gallery.total += entry.len;
            gallery.files.push(file);
            gallery.checkpoint.entries.push(entry);
        }
        if !valid {
            let _ = fs::remove_file(&path);
            if !gallery.files.is_empty() {
                gallery.record();
            }
        }
        gallery
    }
    pub fn count(&self) -> usize {
        self.files.len()
    }
    pub fn bytes(&self) -> u64 {
        self.total
    }
    fn record(&mut self) -> bool {
        let Some(path) = &self.receipt else {
            return false;
        };
        let ok = self
            .checkpoint
            .entries
            .last()
            .is_some_and(|e| e.identity.is_some())
            && path
                .parent()
                .is_some_and(|parent| fs::create_dir_all(parent).is_ok())
            && library::save_json(path, &self.checkpoint).is_ok();
        if !ok {
            let _ = fs::remove_file(path);
            self.receipt = None;
        }
        ok
    }
    pub fn push(&mut self, pic: Picture) -> Result<()> {
        let mut file = settings::part_file(&self.target).map_err(Problem::local)?;
        file.write_all(&pic.data).map_err(Problem::local)?;
        file.flush().map_err(Problem::local)?;
        self.total += pic.data.len() as u64;
        let entry = Entry {
            filename: file
                .path()
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            identity: identity(file.as_file()),
            ext: pic.ext.to_string(),
            len: pic.data.len() as u64,
            digest: if self.receipt.is_some() {
                Sha256::digest(&pic.data).into()
            } else {
                [0; 32]
            },
        };
        self.checkpoint.entries.push(entry);
        self.files.push(file);
        if self.receipt.is_some() {
            self.record();
        }
        Ok(())
    }
    fn clear(&self) {
        if let Some(path) = &self.receipt {
            let _ = fs::remove_file(path);
        }
    }
    pub fn interrupted(mut self, mut problem: Problem, signal: &Signal) -> Problem {
        if let Err(e) = signal.check() {
            problem = e;
        }
        let n = self.files.len();
        if problem.kind != Kind::Cancelled && n != 0 && self.receipt.is_some() {
            // If a keep fails, the next load will reclaim the valid prefix.
            let mut kept = 0;
            for file in self.files.drain(..) {
                if file.keep().is_err() {
                    break;
                }
                kept += 1;
            }
            if kept > 0 {
                problem.checkpoint = true;
                problem.message = format!("{} · 已保留 {kept} 张图片", problem.message);
                return problem;
            }
        }
        self.clear();
        if problem.kind == Kind::Paused {
            problem.message = "已暂停 · 继续时将重新保存图集".into();
        }
        problem
    }
    pub fn assemble(self, staging: &Path) -> Result<()> {
        self.clear();
        for (index, (file, entry)) in self
            .files
            .into_iter()
            .zip(&self.checkpoint.entries)
            .enumerate()
        {
            let name = format!("{:03}.{}", index + 1, entry.ext);
            file.persist_noclobber(staging.join(name))
                .map_err(|e| Problem::local(e.error))?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn work() -> DownloadRequest {
        DownloadRequest {
            aweme_id: "8484".into(),
            images: (1..=3)
                .map(|n| vec![format!("https://p.douyinpic.com/image/{n}?private=token")])
                .collect(),
            ..Default::default()
        }
    }
    fn pic(n: u8) -> Picture {
        Picture {
            ext: "png",
            data: vec![n; 48],
        }
    }
    fn setup(dir: &Path, key: &str) -> PathBuf {
        let mut album = Album::open(dir, key, dir, true, &work());
        album.push(pic(1)).unwrap();
        album.push(pic(2)).unwrap();
        let name = album.files[1].path().to_owned();
        let e = album.interrupted(Problem::new(Kind::Paused, "已暂停"), &Signal::default());
        assert!(e.checkpoint);
        assert!(!fs::read_to_string(receipt(dir, key).unwrap())
            .unwrap()
            .contains("private"));
        name
    }
    #[test]
    fn resume_only_intact_ordered_gallery_and_remove_receipt() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let key = library::key();
        setup(d, &key);
        let mut album = Album::open(d, &key, d, true, &work());
        assert_eq!(album.count(), 2);
        album.push(pic(3)).unwrap();
        assert_eq!(album.bytes(), 144);
        album.assemble(d).unwrap();
        for i in 1..=3 {
            assert_eq!(
                fs::read(d.join(format!("{i:03}.png"))).unwrap(),
                vec![i as u8; 48]
            );
        }
        assert!(!receipt(d, &key).unwrap().exists());
    }
    #[test]
    fn changed_content_reuses_only_the_valid_prefix_and_reordering_restarts() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let key = library::key();
        let name = setup(d, &key);
        fs::write(&name, [7; 48]).unwrap();
        let a = Album::open(d, &key, d, true, &work());
        assert_eq!(a.count(), 1);
        a.interrupted(Problem::network(), &Signal::default());
        let mut reordered = work();
        reordered.images.swap(0, 1);
        let a = Album::open(d, &key, d, true, &reordered);
        assert_eq!(a.count(), 0);
        assert!(!name.exists());
        assert!(!receipt(d, &key).unwrap().exists());
    }
    #[test]
    fn cancel_and_discard_never_delete_a_replacement() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let key = library::key();
        let name = setup(d, &key);
        fs::rename(&name, d.join("old")).unwrap();
        fs::write(&name, "user data").unwrap();
        discard(d, &key, d);
        assert_eq!(fs::read(&name).unwrap(), b"user data");
        let mut album = Album::open(d, &key, d, true, &work());
        album.push(pic(4)).unwrap();
        let path = album.files[0].path().to_owned();
        let sig = Signal::default();
        sig.cancel();
        let err = album.interrupted(Problem::network(), &sig);
        assert_eq!(err.kind, Kind::Cancelled);
        assert!(!path.exists());
    }
}

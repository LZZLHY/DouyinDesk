use crate::{
    download::{Saved, Task as DownloadTask, Worker},
    library::{self, Library, Options, Plan, Record, HISTORY},
    network::{self, Kind, Problem, Signal},
    quality::{DownloadRequest, Export},
    AppEvent,
};
use smol::channel::Sender;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const MAX_ACTIVE: usize = 12;

pub enum State {
    Waiting,
    Running {
        signal: Arc<Signal>,
        detail: String,
        fraction: Option<f32>,
        rate: u64,
    },
    Paused(String),
    Saved(Saved),
    Failed(Problem),
    Cancelled,
}
impl State {
    pub fn active(&self) -> bool {
        matches!(self, Self::Waiting | Self::Running { .. })
    }
    pub fn unfinished(&self) -> bool {
        self.active() || matches!(self, Self::Paused(_))
    }
    pub fn detail(&self) -> String {
        match self {
            Self::Waiting => "排队中".into(),
            Self::Running { signal, detail, .. } => match signal.check() {
                Ok(()) => detail.clone(),
                Err(e) if e.kind == Kind::Paused => "正在暂停…".into(),
                _ => "正在取消…".into(),
            },
            Self::Paused(message) => message.clone(),
            Self::Saved(file) => match &file.warning {
                Some(reason) => format!("{} · {reason}", file.quality),
                None => file.quality.clone(),
            },
            Self::Failed(problem) => problem.message.clone(),
            Self::Cancelled => "已取消".into(),
        }
    }
}

pub struct Job {
    pub id: usize,
    pub request: Arc<DownloadRequest>,
    pub dir: PathBuf,
    pub plan: Plan,
    pub state: State,
    pub key: String,
    pub thumbnail: Option<Arc<gpui_kit::Image>>,
    keywords: String,
}
fn keywords(request: &DownloadRequest) -> String {
    format!(
        "{}\n{}\n{}",
        request.aweme_id,
        request.title(),
        request.author
    )
    .to_lowercase()
}
#[derive(Clone, Debug)]
pub struct SavedCheck {
    pub id: usize,
    path: PathBuf,
    bytes: u64,
    images: usize,
}
impl SavedCheck {
    /// Called on the blocking pool, never from render. Only a complete file
    /// with the saved length, or a gallery with all numbered entries, counts.
    pub fn present(&self) -> bool {
        let Ok(metadata) = std::fs::symlink_metadata(&self.path) else {
            return false;
        };
        if self.images == 0 {
            return metadata.is_file()
                && metadata.len() > 0
                && (self.bytes == 0 || metadata.len() == self.bytes);
        }
        if !metadata.is_dir() || self.images > 60 {
            return false;
        }
        let Ok(entries) = self.path.read_dir() else {
            return false;
        };
        let mut slots = [0u64; 60];
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some((number, ext)) = name.to_str().and_then(|s| s.rsplit_once('.')) else {
                continue;
            };
            if number.len() != 3 || !matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp") {
                continue;
            }
            let Ok(i) = number.parse::<usize>() else {
                continue;
            };
            if !(1..=self.images).contains(&i) {
                continue;
            }
            if let Ok(m) = entry.metadata() {
                if m.is_file() && m.len() > 0 {
                    slots[i - 1] = m.len();
                }
            }
        }
        let sizes = &slots[..self.images];
        !sizes.contains(&0)
            && (self.bytes == 0
                || sizes.iter().try_fold(0u64, |sum, &v| sum.checked_add(v)) == Some(self.bytes))
    }
}
impl Job {
    pub fn saved_check(&self) -> Option<SavedCheck> {
        let State::Saved(saved) = &self.state else {
            return None;
        };
        Some(SavedCheck {
            id: self.id,
            path: saved.path.clone(),
            bytes: saved.bytes,
            images: if self.plan.export == Export::Work {
                self.request.images.len()
            } else {
                0
            },
        })
    }
    pub fn replace_work(&mut self, work: DownloadRequest) {
        self.keywords = keywords(&work);
        self.request = Arc::new(work);
    }
    pub fn title(&self) -> &str {
        self.request.title()
    }
    pub fn needs_page(&self) -> bool {
        matches!(&self.state,State::Failed(e) if matches!(e.kind,Kind::Expired|Kind::Limited))
            || match self.plan.export {
                Export::Cover => self.request.cover.is_empty(),
                Export::Work if !self.request.images.is_empty() => {
                    self.request.images.iter().any(Vec::is_empty)
                }
                Export::Work => self.request.candidates.is_empty(),
                _ => false,
            }
    }
    fn record(&self, options: &Options) -> Option<Record> {
        let saved = match &self.state {
            State::Saved(s) if options.history => Some(s),
            state if state.unfinished() && options.resume && self.plan.resume => None,
            State::Failed(e) if options.resume && self.plan.resume && e.checkpoint => None,
            _ => return None,
        };
        let r = &self.request;
        Some(Record {
            id: r.aweme_id.clone(),
            author: r.author.clone(),
            title: r.title.clone(),
            duration: r.duration,
            published: r.published,
            photos: r.images.len(),
            plan: self.plan.clone(),
            dir: self.dir.clone(),
            file: saved.map(|s| s.path.clone()),
            saved_at: saved.map_or(0, |s| s.at),
            detail: saved.map_or_else(String::new, |s| s.quality.clone()),
            warning: saved.and_then(|s| s.warning.clone()),
            bytes: saved.map_or(0, |s| s.bytes),
            recovery: if saved.is_some() {
                String::new()
            } else {
                self.key.clone()
            },
        })
    }
    pub fn discard_part_now(&self, data: &Path) {
        if self.key.is_empty() || !self.plan.resume {
            return;
        }
        let mut dir = self.dir.clone();
        if self.plan.by_author {
            let name = crate::naming::safe(&self.request.author, 50);
            dir.push(if name.is_empty() { "未署名" } else { &name });
        }
        crate::resume::discard(data, &self.key, &dir);
    }
    pub fn discard_part(&self, data: &Path) {
        if matches!(self.state, State::Saved(_) | State::Cancelled)
            || matches!(&self.state,State::Failed(problem) if !problem.checkpoint)
            || self.key.is_empty()
            || !self.plan.resume
            || self.plan.export != Export::Work
        {
            return;
        }
        let (data, key, dir, author, group) = (
            data.to_path_buf(),
            self.key.clone(),
            self.dir.clone(),
            self.request.author.clone(),
            self.plan.by_author,
        );
        let _ = std::thread::Builder::new()
            .name("discard-checkpoint".into())
            .spawn(move || {
                let dir = if group {
                    let name = crate::naming::safe(&author, 50);
                    dir.join(if name.is_empty() { "未署名" } else { &name })
                } else {
                    dir
                };
                crate::resume::discard(&data, &key, &dir);
            });
    }
}

#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub enum Filter {
    #[default]
    All,
    Active,
    Saved,
    Failed,
}
impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Active => "进行中",
            Self::Saved => "已完成",
            Self::Failed => "失败",
        }
    }
    pub fn matches(self, job: &Job) -> bool {
        match self {
            Self::All => true,
            Self::Active => job.state.unfinished(),
            Self::Saved => matches!(job.state, State::Saved(_)),
            Self::Failed => matches!(job.state, State::Failed(_)),
        }
    }
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Summary {
    pub running: usize,
    pub waiting: usize,
    pub paused: usize,
    pub failed: usize,
    pub rate: u64,
    sum: f32,
    known: usize,
}
impl Summary {
    pub fn fraction(self) -> Option<f32> {
        if self.running == 0 || self.known != self.running {
            return None;
        }
        Some(self.sum / self.running as f32)
    }
}
#[derive(Default)]
pub struct Queue {
    pub jobs: VecDeque<Job>,
    next: usize,
}
impl Queue {
    pub fn restore(records: Vec<Record>) -> Self {
        let mut q = Self::default();
        for r in records {
            if !r.valid() {
                continue;
            }
            if r.file.is_none() && q.pending() >= MAX_ACTIVE {
                continue;
            }
            q.next += 1;
            let request = Arc::new(r.request());
            let state = match r.file {
                Some(path) => State::Saved(Saved {
                    path,
                    quality: r.detail,
                    bytes: r.bytes,
                    at: r.saved_at,
                    warning: r.warning,
                }),
                None => State::Paused("上次未完成 · 继续时重新识别作品".into()),
            };
            q.jobs.push_back(Job {
                id: q.next,
                keywords: keywords(&request),
                request,
                dir: r.dir,
                plan: r.plan,
                state,
                key: r.recovery,
                thumbnail: None,
            });
        }
        q
    }
    pub fn snapshot(&self, options: &Options) -> Library {
        Library {
            options: options.clone(),
            records: self.jobs.iter().filter_map(|j| j.record(options)).collect(),
        }
    }
    pub fn has_capacity(&self) -> bool {
        self.pending() < MAX_ACTIVE
    }
    pub fn visible(&self, filter: Filter, query: &str) -> Vec<usize> {
        // Keep transfer order stable as new items arrive. Reverse only history.
        let mut live = Vec::with_capacity(MAX_ACTIVE);
        let mut paused = Vec::new();
        let mut archive = Vec::with_capacity(self.jobs.len());
        for (index, job) in self.jobs.iter().enumerate() {
            if !filter.matches(job) || (!query.is_empty() && !job.keywords.contains(query)) {
                continue;
            }
            if job.state.active() {
                live.push(index);
            } else if job.state.unfinished() {
                paused.push(index);
            } else {
                archive.push(index);
            }
        }
        live.extend(paused);
        live.extend(archive.into_iter().rev());
        live
    }
    pub fn summary(&self) -> Summary {
        let mut s = Summary::default();
        for j in &self.jobs {
            match &j.state {
                State::Running {
                    rate,
                    fraction,
                    signal,
                    ..
                } => {
                    s.running += 1;
                    if signal.check().is_ok() {
                        s.rate = s.rate.saturating_add(*rate);
                    }
                    if let Some(value) = fraction {
                        s.sum += value.clamp(0., 1.);
                        s.known += 1;
                    }
                }
                State::Waiting => s.waiting += 1,
                State::Paused(_) => s.paused += 1,
                State::Failed(_) => s.failed += 1,
                _ => {}
            }
        }
        s
    }
    pub fn active(&self) -> usize {
        self.jobs.iter().filter(|j| j.state.active()).count()
    }
    pub fn pending(&self) -> usize {
        self.jobs.iter().filter(|j| j.state.unfinished()).count()
    }
    pub fn failures(&self) -> usize {
        self.jobs
            .iter()
            .filter(|j| matches!(j.state, State::Failed(_)))
            .count()
    }
    pub fn job(&self, id: usize) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }
    pub fn job_mut(&mut self, id: usize) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }
    pub fn checks(&self, work: &str, export: Export) -> Vec<SavedCheck> {
        self.jobs
            .iter()
            .rev()
            .filter(|j| j.request.aweme_id == work && j.plan.export == export)
            .filter_map(Job::saved_check)
            .collect()
    }
    pub fn existing(&self, work: &str, export: Export) -> Option<&Saved> {
        self.jobs.iter().rev().find_map(|j| {
            if j.request.aweme_id == work && j.plan.export == export {
                if let State::Saved(s) = &j.state {
                    return Some(s);
                }
            }
            None
        })
    }
    pub fn check(
        &self,
        work: &str,
        export: Export,
        ignore: Option<usize>,
    ) -> Result<(), &'static str> {
        if self.jobs.iter().any(|j| {
            Some(j.id) != ignore
                && j.request.aweme_id == work
                && j.plan.export == export
                && j.state.unfinished()
        }) {
            return Err("此作品已有任务，请在下载列表中继续或取消");
        }
        if self
            .jobs
            .iter()
            .filter(|j| Some(j.id) != ignore && j.state.unfinished())
            .count()
            >= MAX_ACTIVE
        {
            return Err("任务已满，最多同时保留 12 个未完成任务");
        }
        Ok(())
    }
    pub fn add(
        &mut self,
        request: DownloadRequest,
        dir: PathBuf,
        plan: Plan,
        thumbnail: Option<Arc<gpui_kit::Image>>,
        data: &Path,
    ) -> Result<usize, &'static str> {
        self.check(&request.aweme_id, plan.export, None)?;
        while self.jobs.len() >= HISTORY {
            if let Some(i) = self.jobs.iter().position(|j| !j.state.unfinished()) {
                if let Some(old) = self.jobs.remove(i) {
                    old.discard_part(data);
                }
            } else {
                break;
            }
        }
        // Bound the live signed-URL cache independently from the local history.
        // Older failures can re-resolve the work from its ID.
        for job in self
            .jobs
            .iter_mut()
            .rev()
            .filter(|j| !j.state.unfinished())
            .skip(MAX_ACTIVE)
        {
            if !job.request.candidates.is_empty()
                || !job.request.cover.is_empty()
                || job.request.images.iter().any(|v| !v.is_empty())
            {
                Arc::make_mut(&mut job.request).clear_links();
            }
        }
        self.next += 1;
        self.jobs.push_back(Job {
            id: self.next,
            keywords: keywords(&request),
            request: Arc::new(request),
            dir,
            plan,
            state: State::Waiting,
            key: library::key(),
            thumbnail,
        });
        Ok(self.next)
    }
    pub fn start_waiting(&mut self, tx: &Sender<AppEvent>, data: &Path, workers: usize) {
        let busy = self
            .jobs
            .iter()
            .filter(|j| matches!(j.state, State::Running { .. }))
            .count();
        let mut slots = workers.clamp(1, 5).saturating_sub(busy);
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| matches!(j.state, State::Waiting))
        {
            if slots == 0 {
                break;
            }
            let signal = Arc::new(Signal::default());
            job.state = State::Running {
                signal: signal.clone(),
                detail: "正在连接…".into(),
                fraction: None,
                rate: 0,
            };
            let worker = Worker {
                id: job.id,
                signal,
                tx: tx.clone(),
            };
            let task = DownloadTask {
                request: job.request.clone(),
                dir: job.dir.clone(),
                data: data.to_owned(),
                plan: job.plan.clone(),
                key: job.key.clone(),
            };
            if std::thread::Builder::new()
                .name(format!("download-{}", job.id))
                .spawn(move || worker.run(task))
                .is_err()
            {
                job.state = State::Failed(Problem::new(Kind::Network, "无法启动下载线程"));
            } else {
                slots -= 1;
            }
        }
    }
    pub fn promote(&mut self, id: usize) -> bool {
        let Some(pos) = self
            .jobs
            .iter()
            .position(|j| j.id == id && matches!(j.state, State::Waiting))
        else {
            return false;
        };
        let Some(front) = self
            .jobs
            .iter()
            .position(|j| matches!(j.state, State::Waiting))
        else {
            return false;
        };
        if pos == front {
            return false;
        }
        let job = self.jobs.remove(pos).expect("existing waiting job");
        self.jobs.insert(front, job);
        true
    }
    pub fn hold_waiting(&mut self) {
        for j in &mut self.jobs {
            if matches!(j.state, State::Waiting)
                && matches!(j.plan.export, Export::Work | Export::Cover)
            {
                j.state = State::Paused("服务暂时限流，请稍后手动继续".to_owned());
            }
        }
    }
    pub fn pause(&mut self, id: usize) {
        if let Some(job) = self.job_mut(id) {
            match &job.state {
                State::Running { signal, .. } => signal.pause(),
                State::Waiting => job.state = State::Paused("已暂停".into()),
                _ => {}
            }
        }
    }
    pub fn cancel(&mut self, id: usize, data: &Path) {
        if let Some(job) = self.job_mut(id) {
            match &job.state {
                State::Running { signal, .. } => signal.cancel(),
                State::Waiting | State::Paused(_) | State::Failed(_) => {
                    job.discard_part(data);
                    job.key = library::key();
                    job.state = State::Cancelled;
                    Arc::make_mut(&mut job.request).clear_links();
                }
                _ => {}
            }
        }
    }
    pub fn finish(&mut self, id: usize, result: network::Result<Saved>) {
        if let Some(job) = self.job_mut(id) {
            let State::Running { signal, .. } = &job.state else {
                return;
            };
            job.state = match result {
                Ok(file) => State::Saved(file),
                Err(_) if signal.check().is_err_and(|e| e.kind == Kind::Cancelled) => {
                    State::Cancelled
                }
                Err(e) if e.kind == Kind::Cancelled => State::Cancelled,
                Err(e) if e.kind == Kind::Paused => State::Paused(e.message),
                Err(e) => State::Failed(e),
            };
            if matches!(job.state, State::Saved(_) | State::Cancelled)
                || matches!(&job.state,State::Failed(e) if e.kind==Kind::Expired)
            {
                Arc::make_mut(&mut job.request).clear_links();
            }
        }
        // The previous file may have been moved outside the app. A fresh
        // save can reclaim that exact pathname. Show one current record.
        if let Some(job) = self.job(id) {
            if let State::Saved(file) = &job.state {
                let (work, export, path) = (
                    job.request.aweme_id.clone(),
                    job.plan.export,
                    file.path.clone(),
                );
                self.jobs.retain(|j| {
                    j.id == id
                        || j.request.aweme_id != work
                        || j.plan.export != export
                        || !matches!(&j.state,State::Saved(other) if other.path==path)
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(id: usize) -> DownloadRequest {
        DownloadRequest {
            aweme_id: id.to_string(),
            ..Default::default()
        }
    }
    #[test]
    fn bounds_concurrency_and_preserves_paused_jobs() {
        let tmp = crate::test_dir();
        let dir = tmp.path();
        let mut q = Queue::default();
        let plan = Plan::new(&Options::default());
        for i in 1..=MAX_ACTIVE {
            q.add(request(i), dir.to_owned(), plan.clone(), None, dir)
                .unwrap();
        }
        assert!(q
            .add(request(30), dir.to_owned(), plan.clone(), None, dir)
            .is_err());
        q.pause(1);
        assert_eq!(q.pending(), 12);
        assert_eq!(q.active(), 11);
        assert!(q.check("1", Export::Work, None).is_err());
        q.cancel(1, dir);
        assert!(q.check("2", Export::Work, None).is_err());
        q.add(request(1), dir.to_owned(), plan, None, dir).unwrap();
        let (tx, rx) = smol::channel::unbounded();
        q.start_waiting(&tx, dir, 3);
        q.start_waiting(&tx, dir, 3);
        assert_eq!(
            q.jobs
                .iter()
                .filter(|j| matches!(j.state, State::Running { .. }))
                .count(),
            3
        );
        q.cancel(2, dir);
        q.finish(2, Err(Problem::network()));
        assert!(matches!(q.job(2).unwrap().state, State::Cancelled));
        for _ in 0..3 {
            let _ = rx.recv_blocking().unwrap();
        }
    }
    #[test]
    fn history_privacy_restore_and_incomplete_jobs() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let mut q = Queue::default();
        let mut opts = Options::default();
        for i in 1..=2 {
            q.add(request(i), d.to_owned(), Plan::new(&opts), None, d)
                .unwrap();
        }
        q.job_mut(1).unwrap().state = State::Saved(Saved {
            path: d.join("clip.mp4"),
            quality: "1080p".into(),
            at: 5,
            bytes: 500,
            warning: None,
        });
        let snapshot = q.snapshot(&opts);
        assert_eq!(snapshot.records.len(), 2);
        let restored = Queue::restore(snapshot.records);
        assert_eq!(restored.active(), 0);
        assert_eq!(restored.pending(), 1);
        assert!(restored.existing("1", Export::Work).is_some());
        assert!(restored.job(2).unwrap().needs_page());
        opts.history = false;
        assert_eq!(q.snapshot(&opts).records.len(), 1);
        opts.resume = false;
        assert!(q.snapshot(&opts).records.is_empty());
    }

    #[test]
    fn validate_against_actual_saved_files_before_skipping() {
        let tmp = crate::test_dir();
        let dir = tmp.path();
        let path = dir.join("old.mp4");
        let check = SavedCheck {
            id: 1,
            path: path.clone(),
            bytes: 4,
            images: 0,
        };
        assert!(!check.present());
        std::fs::write(&path, "ab").unwrap();
        assert!(!check.present());
        std::fs::write(&path, "abcd").unwrap();
        assert!(check.present());
        std::fs::rename(&path, dir.join("moved.mp4")).unwrap();
        assert!(!check.present());
        let album = SavedCheck {
            id: 2,
            path: dir.to_path_buf(),
            bytes: 7,
            images: 2,
        };
        std::fs::write(dir.join("001.webp"), "abcd").unwrap();
        std::fs::write(dir.join("作品 - 封面.jpg"), "abc").unwrap();
        assert!(!album.present());
        std::fs::write(dir.join("002.jpg"), "abc").unwrap();
        assert!(album.present());
    }
    #[test]
    fn active_first_search_and_reorder_do_not_change_task_ids() {
        let root = crate::test_dir();
        let d = root.path();
        let mut q = Queue::default();
        for i in 1..=5 {
            let mut r = request(i);
            r.author = format!("Author {i}");
            r.title = format!("海岸 {i}");
            q.add(r, d.to_owned(), Plan::default(), None, d).unwrap();
        }
        q.job_mut(1).unwrap().state = State::Cancelled;
        q.job_mut(4).unwrap().state = State::Paused("已暂停".into());
        q.job_mut(5).unwrap().state = State::Failed(Problem::network());
        let ids = |q: &Queue, f, term: &str| {
            q.visible(f, term)
                .iter()
                .map(|&i| q.jobs[i].id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&q, Filter::All, ""), vec![2, 3, 4, 5, 1]);
        assert_eq!(ids(&q, Filter::Active, "author 2"), vec![2]);
        assert_eq!(ids(&q, Filter::Failed, "海岸"), vec![5]);
        assert!(q.promote(3));
        assert!(!q.promote(5));
        assert_eq!(ids(&q, Filter::Active, ""), vec![3, 2, 4]);
        assert_eq!(q.job(2).unwrap().request.aweme_id, "2");
    }

    #[test]
    fn unknown_lengths_never_show_a_fake_combined_percentage() {
        let root = crate::test_dir();
        let d = root.path();
        let mut q = Queue::default();
        for i in 1..=2 {
            q.add(request(i), d.to_owned(), Plan::default(), None, d)
                .unwrap();
            q.job_mut(i).unwrap().state = State::Running {
                signal: Arc::default(),
                detail: String::new(),
                fraction: (i == 1).then_some(0.5),
                rate: 1000,
            };
        }
        let s = q.summary();
        assert_eq!(s.rate, 2000);
        assert_eq!(s.fraction(), None);
        if let State::Running { fraction, .. } = &mut q.job_mut(2).unwrap().state {
            *fraction = Some(0.2);
        }
        assert_eq!(q.summary().fraction(), Some(0.35));
        q.pause(1);
        assert_eq!(q.summary().rate, 1000);
    }

    #[test]
    fn same_reclaimed_path_has_one_current_row_but_numbered_copies_remain() {
        let d = crate::test_dir();
        let mut q = Queue::default();
        for name in ["work.mp4", "work (2).mp4", "work.mp4"] {
            let id = q
                .add(
                    request(77),
                    d.path().into(),
                    Plan::default(),
                    None,
                    d.path(),
                )
                .unwrap();
            q.job_mut(id).unwrap().state = State::Running {
                signal: Arc::default(),
                fraction: None,
                rate: 0,
                detail: String::new(),
            };
            q.finish(
                id,
                Ok(Saved {
                    path: d.path().join(name),
                    quality: "HD".into(),
                    bytes: 44,
                    at: 10,
                    warning: None,
                }),
            );
        }
        assert_eq!(q.jobs.len(), 2);
        assert_eq!(q.jobs.back().unwrap().id, 3);
        assert_eq!(q.jobs.front().unwrap().id, 2);
    }

    #[test]
    fn throttling_holds_only_waiting_remote_transfers() {
        let tmp = crate::test_dir();
        let dir = tmp.path();
        let mut q = Queue::default();
        for (i, export) in [Export::Work, Export::Cover, Export::Json, Export::Text]
            .into_iter()
            .enumerate()
        {
            q.add(
                request(i + 1),
                dir.into(),
                Plan {
                    export,
                    ..Default::default()
                },
                None,
                dir,
            )
            .unwrap();
        }
        q.hold_waiting();
        assert_eq!(q.active(), 2);
        assert_eq!(q.pending(), 4);
        assert!(matches!(q.job(1).unwrap().state, State::Paused(_)));
        assert!(matches!(q.job(3).unwrap().state, State::Waiting));
    }
}

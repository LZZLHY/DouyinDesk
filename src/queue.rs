use crate::{
    download::{self, Saved},
    AppEvent, DownloadRequest,
};
use smol::channel::Sender;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

const WORKERS: usize = 3;
const MAX_ACTIVE: usize = 12;
const HISTORY: usize = 30;

pub enum State {
    Waiting,
    Running {
        cancel: Arc<AtomicBool>,
        detail: String,
        fraction: Option<f32>,
    },
    Saved(Saved),
    Failed(String),
    Cancelled,
}

impl State {
    pub fn active(&self) -> bool {
        matches!(self, Self::Waiting | Self::Running { .. })
    }
    pub fn detail(&self) -> String {
        match self {
            Self::Waiting => "排队中".into(),
            Self::Running { cancel, detail, .. } => {
                if cancel.load(Ordering::Relaxed) {
                    "正在取消…".into()
                } else {
                    detail.clone()
                }
            }
            Self::Saved(file) if file.quality.is_empty() => "已保存".into(),
            Self::Saved(file) => format!("已保存  ·  {}", file.quality),
            Self::Failed(message) => message.clone(),
            Self::Cancelled => "已取消".into(),
        }
    }
}

pub struct Job {
    pub id: usize,
    pub request: DownloadRequest,
    pub dir: PathBuf,
    pub state: State,
}

impl Job {
    pub fn title(&self) -> &str {
        if self.request.title.is_empty() {
            "抖音视频"
        } else {
            &self.request.title
        }
    }
}

#[derive(Default)]
pub struct Queue {
    pub jobs: VecDeque<Job>,
    next: usize,
}

impl Queue {
    pub fn active(&self) -> usize {
        self.jobs.iter().filter(|job| job.state.active()).count()
    }
    pub fn job_mut(&mut self, id: usize) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }

    pub fn add(&mut self, request: DownloadRequest, dir: PathBuf) -> Result<(), &'static str> {
        if self
            .jobs
            .iter()
            .any(|job| job.request.aweme_id == request.aweme_id && job.state.active())
        {
            return Err("该视频已在下载列表中");
        }
        if self.active() >= MAX_ACTIVE {
            return Err("下载列表已满，请等待部分任务完成");
        }
        if self.jobs.len() >= HISTORY {
            if let Some(pos) = self.jobs.iter().position(|j| !j.state.active()) {
                self.jobs.remove(pos);
            }
        }
        self.next += 1;
        self.jobs.push_back(Job {
            id: self.next,
            request,
            dir,
            state: State::Waiting,
        });
        Ok(())
    }

    pub fn start_waiting(&mut self, tx: &Sender<AppEvent>) {
        let busy = self
            .jobs
            .iter()
            .filter(|j| matches!(j.state, State::Running { .. }))
            .count();
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| matches!(j.state, State::Waiting))
            .take(WORKERS.saturating_sub(busy))
        {
            let cancel = Arc::new(AtomicBool::new(false));
            job.state = State::Running {
                cancel: cancel.clone(),
                detail: "正在连接…".into(),
                fraction: None,
            };
            let (id, req, dir, tx) = (job.id, job.request.clone(), job.dir.clone(), tx.clone());
            if std::thread::Builder::new()
                .name(format!("download-{id}"))
                .spawn(move || download::run(id, req, dir, cancel, tx))
                .is_err()
            {
                job.state = State::Failed("无法启动下载线程".into());
            }
        }
    }

    pub fn cancel(&mut self, id: usize) {
        if let Some(job) = self.job_mut(id) {
            match &job.state {
                State::Running { cancel, .. } => cancel.store(true, Ordering::Relaxed),
                State::Waiting => job.state = State::Cancelled,
                _ => {}
            }
        }
    }

    pub fn finish(&mut self, id: usize, result: Result<Saved, String>) {
        if let Some(job) = self.job_mut(id) {
            let State::Running { cancel, .. } = &job.state else {
                return;
            };
            job.state = match result {
                Ok(file) => State::Saved(file),
                Err(_) if cancel.load(Ordering::Relaxed) => State::Cancelled,
                Err(reason) => State::Failed(reason),
            };
            // A completed record never needs its expiring media URLs again.
            if matches!(job.state, State::Saved(_)) {
                job.request.candidates.clear();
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
            title: String::new(),
            author: String::new(),
            candidates: Vec::new(),
        }
    }

    #[test]
    fn deduplicates_active_only_and_bounds_concurrency() {
        let mut queue = Queue::default();
        for id in 1..=MAX_ACTIVE {
            queue.add(request(id), "a".into()).unwrap();
        }
        assert!(queue.add(request(99), "b".into()).is_err());
        queue.cancel(1);
        assert!(queue.add(request(2), "b".into()).is_err());
        queue.add(request(1), "b".into()).unwrap();
        assert_eq!(queue.jobs.front().unwrap().dir, PathBuf::from("a"));
        assert_eq!(queue.jobs.back().unwrap().dir, PathBuf::from("b"));
        let (tx, _rx) = smol::channel::unbounded();
        queue.start_waiting(&tx);
        queue.start_waiting(&tx);
        assert_eq!(
            queue
                .jobs
                .iter()
                .filter(|j| matches!(j.state, State::Running { .. }))
                .count(),
            WORKERS
        );
        queue.cancel(2);
        queue.finish(2, Err("cancel".into()));
        assert!(matches!(queue.job_mut(2).unwrap().state, State::Cancelled));
        assert_eq!(queue.active(), MAX_ACTIVE - 1);
    }
}

//! Explicitly imported links are consumed only while a queue slot is available.
//! Prepared URLs are held in memory until a work ID has been independently
//! resolved. Paused/error states never resume just because a transfer ended.
use crate::navigation;
use std::collections::VecDeque;

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum ImportState {
    Resolving,
    Full,
    Paused,
    NeedsAttention,
    Limited,
}

pub struct Batch {
    pub links: VecDeque<String>,
    pub target: Option<String>,
    pub current: String,
    pub successes: usize,
    pub skipped: usize,
    pub total: usize,
    pub state: ImportState,
}
impl Batch {
    pub fn new(links: Vec<String>) -> Self {
        Self {
            total: links.len(),
            links: links.into(),
            target: None,
            current: String::new(),
            successes: 0,
            skipped: 0,
            state: ImportState::Resolving,
        }
    }
    pub fn completed(&self) -> usize {
        self.successes + self.skipped
    }
    pub fn is_active(&self) -> bool {
        self.state == ImportState::Resolving
    }
    pub fn ready(&self, capacity: bool) -> bool {
        capacity && self.state == ImportState::Full
    }
    pub fn mark(&mut self, added: bool) {
        if self.current.is_empty() {
            return;
        }
        if added {
            self.successes += 1;
        } else {
            self.skipped += 1;
        }
        self.current.clear();
        self.target = None;
    }
    /// Account for an accepted job before any worker can finish. Retain the
    /// next explicit link without navigating until the UI consumes the event.
    pub fn accepted(&mut self, added: bool) {
        self.mark(added);
        if let Some(link) = self.links.pop_front() {
            self.target = navigation::work_id(&link);
            self.current = link;
        }
    }
    pub fn prepare(&mut self, capacity: bool) -> Option<String> {
        if self.current.is_empty() {
            self.current = self.links.pop_front()?;
        }
        self.target = navigation::work_id(&self.current);
        self.state = if capacity {
            ImportState::Resolving
        } else {
            ImportState::Full
        };
        if capacity {
            Some(self.current.clone())
        } else {
            None
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn list(n: usize) -> Vec<String> {
        (1..=n)
            .map(|i| format!("https://www.douyin.com/video/{i}"))
            .collect()
    }
    #[test]
    fn full_queue_holds_the_next_link_without_losing_or_reordering_it() {
        let mut b = Batch::new(list(35));
        let mut count = 0;
        for i in 1..=35 {
            if count >= 12 {
                assert_eq!(b.prepare(false), None);
                assert!(!b.ready(false));
                assert!(b.ready(true));
                assert_eq!(b.target.as_deref(), Some(i.to_string().as_str()));
                count -= 1;
            }
            assert_eq!(
                b.prepare(true),
                Some(format!("https://www.douyin.com/video/{i}"))
            );
            b.mark(true);
            b.mark(false);
            count += 1;
        }
        assert_eq!(b.successes, 35);
        assert_eq!(b.skipped, 0);
        assert_eq!(b.prepare(true), None);
    }
    #[test]
    fn user_pause_and_verification_roundtrip_the_exact_work() {
        let mut batch = Batch::new(list(3));
        let first = batch.prepare(true);
        batch.state = ImportState::Paused;
        assert!(!batch.ready(true));
        assert_eq!(batch.prepare(true), first);
        batch.state = ImportState::NeedsAttention;
        assert!(!batch.ready(true));
        batch.mark(false);
        assert_eq!(
            batch.prepare(true),
            Some("https://www.douyin.com/video/2".into())
        );
        assert_eq!(batch.skipped, 1);
    }

    #[test]
    fn fast_429_after_enqueue_can_never_replay_the_accepted_work() {
        let mut batch = Batch::new(list(3));
        batch.prepare(true);
        batch.accepted(true);
        batch.state = ImportState::Limited;
        assert_eq!(batch.successes, 1);
        assert!(!batch.ready(true));
        assert_eq!(batch.target.as_deref(), Some("2"));
        assert_eq!(batch.links.len(), 1);
        assert_eq!(
            batch.prepare(true).as_deref(),
            Some("https://www.douyin.com/video/2")
        );
        batch.accepted(false);
        assert_eq!(batch.target.as_deref(), Some("3"));
        assert_eq!(batch.completed(), 2);
        batch.accepted(true);
        assert_eq!(batch.completed(), 3);
        assert!(batch.prepare(true).is_none());
    }
}

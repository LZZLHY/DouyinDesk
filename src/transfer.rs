//! Native download intent, tool-bar selection and recovery. A passive preview
//! is never enough to enqueue a job. A fresh token and expected ID must match.
use super::*;
use network::Kind;
use queue::Filter;

// A missing feed resource may only lead to the same work's canonical page.
// Never accept a navigation URL supplied by page script.
fn feed_detail(
    current: &str,
    href: &str,
    id: &str,
    photos: bool,
    expected: Option<&str>,
    preview: Option<&str>,
) -> Option<String> {
    let url = navigation::web_url(current)?;
    (href == current
        && matches!(url.host_str(), Some("www.douyin.com" | "douyin.com"))
        && url.scheme() == "https"
        && navigation::work_id(current).is_none()
        && navigation::valid_id(id)
        && id != "0"
        && expected.is_none_or(|v| v == id)
        && preview.is_none_or(|v| v == id))
    .then(|| quality::page(id, photos))
}

impl AppView {
    pub(crate) fn persist(&self) {
        if let Some(writer) = &self.writer {
            if !writer.store(self.queue.snapshot(&self.options)) {
                let _ = self.tx.try_send(AppEvent::LibraryError);
            }
        }
    }
    pub(crate) fn remember_window(&mut self, window: &Window) {
        let current = window.window_bounds();
        let size = current.get_bounds().size;
        let origin = current.get_bounds().origin;
        self.options.maximized = matches!(current, WindowBounds::Maximized(_));
        self.options.position = Some((
            f32::from(origin.x).round() as i32,
            f32::from(origin.y).round() as i32,
        ));
        let (w, h) = (
            f32::from(size.width).round() as u32,
            f32::from(size.height).round() as u32,
        );
        if w >= 760 && h >= 500 {
            self.options.width = w;
            self.options.height = h;
            self.options.window_layout = 1;
        }
    }
    pub(crate) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.resolving = None;
        self.expect = None;
        self.preview = None;
        self.player_visible = false;
        self.validating = false;
        self.preview_choice = None;
        self.local_copy = false;
        self.local_probe = None;
        self.thumbnail = None;
        if let Some(signal) = self.cover_signal.take() {
            signal.cancel();
        }
        self.chosen = None;
        if self.panel == Some(Panel::Quality) {
            self.panel = None;
        }
        self.duplicate = None;
        self.duplicate_id = None;
    }
    pub(crate) fn request_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_as(Intent::Save, window, cx);
    }
    pub(crate) fn request_as(
        &mut self,
        intent: Intent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.browser_failure.is_some() && !self.editing && self.pending_download.is_none() {
            let url = self.current.clone();
            self.reconnect(&url, window, cx);
            return;
        }
        if self.validating {
            self.info("正在核对已保存的文件…", cx);
            return;
        }
        if self.pending_download.is_some() {
            self.panel = Some(Panel::Settings);
            cx.notify();
            return;
        }
        if self.duplicate.is_some() {
            self.panel = Some(Panel::Quality);
            cx.notify();
            return;
        }
        if self.editing && !self.address.read(cx).value().trim().is_empty() {
            self.submit(window, cx);
            return;
        }
        if self.batch.is_some() || self.deferred.is_some() {
            if self.batch.is_some() {
                self.panel = Some(Panel::Import);
                cx.notify();
            } else {
                self.warn("请先完成或停止正在识别的作品", cx);
            }
            return;
        }
        if self.loading {
            self.warn("页面正在切换，请稍候", cx);
            return;
        }
        if self.panel == Some(Panel::Quality) && intent == Intent::Choose && self.chosen.is_some() {
            self.panel = None;
            self.chosen = None;
            cx.notify();
            return;
        }
        self.resolve(intent, window, cx);
    }
    pub(crate) fn resolve(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        if self.resolving.is_some() || self.picking || self.closing || self.validating {
            return;
        }
        let expected = match intent {
            Intent::Retry(id) => self.queue.job(id).map(|j| j.request.aweme_id.clone()),
            Intent::Batch => self.batch.as_ref().and_then(|b| b.target.clone()),
            _ => navigation::work_id(&self.current)
                .or_else(|| self.preview.as_ref().map(|p| p.aweme_id.clone())),
        };
        if matches!(intent, Intent::Retry(_) | Intent::Batch) && expected.is_none() {
            self.stop_import();
            self.warn("无法核对原作品编号，请在作品页手动下载", cx);
            return;
        }
        #[cfg(feature = "ui-fixtures")]
        if fixture_mode() {
            let request = fixtures::request();
            self.intent = intent;
            self.resolved(request, window, cx);
            return;
        }
        let Some(view) = &self.webview else {
            return;
        };
        self.counter = self.counter.wrapping_add(1);
        let token = self.counter;
        let id = expected.as_deref().unwrap_or_default();
        debug_assert!(id.is_empty() || navigation::valid_id(id));
        if view
            .read(cx)
            .raw()
            .evaluate_script(&format!(
                "window.__douyinDesk?.downloadCurrent({token},'{id}')"
            ))
            .is_err()
        {
            self.stop_import();
            self.warn("无法识别作品，请刷新重试", cx);
            return;
        }
        self.intent = intent;
        self.expect = expected;
        self.resolving = Some(token);
        self.info("正在确认当前作品…", cx);
        cx.spawn_in(window, async move |this, cx| {
            smol::Timer::after(Duration::from_secs(8)).await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.resolving == Some(token) {
                    this.resolving = None;
                    this.expect = None;
                    this.problem_resolving("页面未响应，请刷新并等待作品加载", cx);
                }
            });
        })
        .detach();
    }
    fn problem_resolving(&mut self, message: &str, cx: &mut Context<Self>) {
        self.feed_target = None;
        self.resume_jobs.clear();
        if self.intent == Intent::Batch {
            self.hold_batch();
        }
        self.deferred = None;
        self.warn(message, cx);
    }
    fn resolved(&mut self, r: DownloadRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.expect.as_ref().is_some_and(|id| id != &r.aweme_id)
            || navigation::work_id(&self.current).is_some_and(|id| id != r.aweme_id)
        {
            self.problem_resolving("当前作品已切换，未下载其他作品", cx);
            return;
        }
        self.expect = None;
        if let Intent::Retry(id) = self.intent {
            let Some(job) = self.queue.job(id) else {
                return;
            };
            if job.request.aweme_id != r.aweme_id {
                self.warn("作品编号不一致，已停止", cx);
                return;
            }
            if job.plan.export == Export::Work
                && job.request.images.is_empty() != r.images.is_empty()
            {
                self.resume_jobs.clear();
                self.warn("原作品的内容类型已改变，请重新选择保存内容", cx);
                return;
            }
            let plan = job.plan.clone();
            if matches!(&job.state,State::Failed(e) if e.kind==Kind::Local) {
                self.pending_download = Some(Pending {
                    request: r,
                    plan,
                    retry: Some(id),
                });
                self.choose_directory(cx);
            } else {
                self.retry_resolved(id, r, plan, cx);
                if self.queue.job(id).is_some_and(|j| j.state.active()) {
                    self.next_recovery(window, cx);
                } else {
                    self.resume_jobs.clear();
                }
            }
            return;
        }
        if self.intent == Intent::Batch {
            if !self
                .batch
                .as_ref()
                .is_some_and(|b| b.target.as_ref() == Some(&r.aweme_id))
            {
                self.hold_batch();
                return;
            }
            if self.queue.jobs.iter().any(|j| {
                j.request.aweme_id == r.aweme_id
                    && j.plan.export == Export::Work
                    && j.state.unfinished()
            }) {
                self.advance_batch(false, window, cx);
                return;
            }
        }
        if self.intent == Intent::Batch && r.images.is_empty() && r.candidates.is_empty() {
            self.hold_batch();
            self.warn("没有可用的完整视频，可跳过或重新打开此作品", cx);
            return;
        }
        if self.intent == Intent::Choose
            || (self.options.mode == Mode::Ask && self.intent != Intent::Batch)
            || (r.images.is_empty() && r.candidates.is_empty())
        {
            self.chosen = Some(r);
            self.panel = Some(Panel::Quality);
            self.info("选择本次保存内容", cx);
            return;
        }
        let mut plan = Plan::new(&self.options);
        if self.intent == Intent::Batch && plan.mode == Mode::Ask {
            plan.mode = Mode::Best;
        }
        self.prepare(
            Pending {
                request: r,
                plan,
                retry: None,
            },
            false,
            cx,
        );
    }
    pub(crate) fn choose(
        &mut self,
        export: Export,
        variant: Option<quality::Variant>,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.chosen.take() else {
            return;
        };
        let mut plan = Plan::new(&self.options);
        self.intent = Intent::Choose;
        plan.export = export;
        plan.variant = variant;
        if plan.mode == Mode::Ask {
            plan.mode = Mode::Best;
        }
        self.panel = None;
        self.prepare(
            Pending {
                request,
                plan,
                retry: None,
            },
            false,
            cx,
        );
    }
    pub(crate) fn accept_duplicate(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.duplicate.take() {
            self.duplicate_id = None;
            self.panel = None;
            self.prepare(p, true, cx);
        }
    }
    fn prepare(&mut self, pending: Pending, confirmed: bool, cx: &mut Context<Self>) {
        if self.picking || self.closing || self.pending_download.is_some() {
            return;
        }
        let (r, plan) = (&pending.request, &pending.plan);
        if let Err(m) = self.queue.check(&r.aweme_id, plan.export, pending.retry) {
            self.warn(m, cx);
            self.hold_batch();
            return;
        }
        if !confirmed {
            let checks = self.queue.checks(&r.aweme_id, plan.export);
            if !checks.is_empty() {
                self.validating = true;
                let generation = self.generation;
                let intent = self.intent;
                self.info("正在核对本地文件…", cx);
                cx.spawn(async move |this, cx| {
                    let existing = smol::unblock(move || {
                        checks.into_iter().find(|item| item.present()).map(|c| c.id)
                    })
                    .await;
                    let _ = this.update(cx, |this, cx| {
                        if generation != this.generation || !this.validating || this.closing {
                            return;
                        }
                        this.validating = false;
                        if intent == Intent::Batch
                            && this.batch.as_ref().is_none_or(|b| {
                                !b.is_active()
                                    || b.target.as_ref() != Some(&pending.request.aweme_id)
                            })
                        {
                            return;
                        }
                        if let Some(id) = existing.filter(|id| {
                            this.queue
                                .job(*id)
                                .is_some_and(|j| matches!(j.state, State::Saved(_)))
                        }) {
                            if intent == Intent::Batch {
                                this.advance_event(false, cx);
                            } else {
                                this.duplicate = Some(pending);
                                this.duplicate_id = Some(id);
                                this.panel = Some(Panel::Quality);
                                this.info("此作品已保存在本地", cx);
                            }
                        } else {
                            this.prepare(pending, true, cx);
                        }
                    });
                })
                .detach();
                return;
            }
        }
        self.pending_download = Some(pending);
        if let Some(dir) = self.dir.clone() {
            // A saved path can become unavailable between downloads. Run the
            // same exclusive, temporary-file probe on a background worker.
            self.use_directory(dir, false, false, cx);
        } else {
            self.choose_directory(cx);
        }
    }

    fn retry_resolved(
        &mut self,
        id: usize,
        r: DownloadRequest,
        plan: Plan,
        cx: &mut Context<Self>,
    ) {
        if let Err(m) = self.queue.check(&r.aweme_id, plan.export, Some(id)) {
            self.warn(m, cx);
            return;
        }
        if let Some(job) = self.queue.job_mut(id) {
            if job.state.active() || matches!(job.state, State::Saved(_)) {
                return;
            }
            if plan
                .variant
                .as_ref()
                .is_some_and(|v| !r.candidates.iter().any(|c| c.variant() == *v))
            {
                job.discard_part(&self.data);
                job.state = State::Cancelled;
                job.key = library::key();
                Arc::make_mut(&mut job.request).clear_links();
                self.persist();
                self.chosen = Some(r);
                self.panel = Some(Panel::Quality);
                self.warn("上次选择的画质已不可用，请重新选择", cx);
                return;
            }
            if job.plan.by_author && r.author != job.request.author {
                job.discard_part(&self.data);
                job.key = library::key();
            }
            job.replace_work(r);
            job.plan = plan;
            job.state = State::Waiting;
            self.start();
            self.info("已重新加入下载队列", cx);
        }
    }
    pub(crate) fn enqueue_pending(&mut self, pending: Pending, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        if pending.retry.is_none()
            && self.intent == Intent::Batch
            && self.batch.as_ref().is_none_or(|b| !b.is_active())
        {
            self.warn("导入已暂停，请稍后继续", cx);
            return;
        }
        let Some(dir) = self.dir.clone() else {
            return;
        };
        let Pending {
            request,
            plan,
            retry,
        } = pending;
        if let Some(id) = retry {
            if let Some(job) = self.queue.job_mut(id) {
                if job.dir != dir {
                    job.discard_part(&self.data);
                    job.key = library::key();
                    job.dir = dir;
                }
            }
            self.retry_resolved(id, request, plan, cx);
            return;
        }
        let cover = self
            .preview
            .as_ref()
            .filter(|p| p.aweme_id == request.aweme_id)
            .and(self.thumbnail.clone());
        match self.queue.add(request, dir, plan, cover, &self.data) {
            Ok(_) => {
                if self.intent == Intent::Batch && self.batch.is_some() {
                    self.advance_event(true, cx);
                }
                self.start();
                self.info("已加入下载列表", cx);
            }
            Err(message) => {
                self.hold_batch();
                self.warn(message, cx);
            }
        }
    }
    fn advance_event(&mut self, success: bool, cx: &mut Context<Self>) {
        let Some(batch) = self.batch.as_mut() else {
            return;
        };
        batch.accepted(success);
        let serial = self.counter;
        let tx = self.tx.clone();
        cx.spawn(async move |_, _| {
            let _ = tx.send(AppEvent::AdvanceBatch(serial)).await;
        })
        .detach();
    }
    pub(crate) fn start(&mut self) {
        let _ = self.tx.try_send(AppEvent::QueueChanged);
        self.queue
            .start_waiting(&self.tx, &self.data, self.options.workers);
        self.persist();
    }
    pub(crate) fn pause(&mut self, id: usize, cx: &mut Context<Self>) {
        self.queue.pause(id);
        let _ = self.tx.try_send(AppEvent::QueueChanged);
        self.persist();
        cx.notify();
    }
    pub(crate) fn cancel(&mut self, id: usize, cx: &mut Context<Self>) {
        self.resume_jobs.retain(|v| *v != id);
        if self.deferred == Some(Intent::Retry(id))
            || (self.resolving.is_some() && self.intent == Intent::Retry(id))
        {
            self.stop_recovery();
        }
        self.queue.cancel(id, &self.data);
        let _ = self.tx.try_send(AppEvent::CapacityAvailable);
        self.persist();
        self.info("已请求取消下载", cx);
    }
    fn stop_recovery(&mut self) {
        self.counter = self.counter.wrapping_add(1);
        self.deferred = None;
        self.resolving = None;
        self.expect = None;
        self.intent = Intent::Save;
        self.resume_jobs.clear();
    }
    pub(crate) fn retry(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.batch.as_ref().is_some_and(Batch::is_active) {
            self.warn("请先暂停导入，或等待当前操作完成", cx);
            return;
        }
        let Some(job) = self.queue.job(id) else {
            return;
        };
        if job.state.active() || matches!(job.state, State::Saved(_)) {
            return;
        }
        if let Err(message) = self
            .queue
            .check(&job.request.aweme_id, job.plan.export, Some(id))
        {
            self.warn(message, cx);
            return;
        }
        if job.needs_page() {
            if let Some(batch) = self.batch.as_mut() {
                batch.state = ImportState::Paused;
            }
            // Keep the pending import and the source of this recovery independent.
            let page = job.request.page();
            self.go(&page, window, cx);
            if self.loading {
                self.defer(Intent::Retry(id), window, cx);
            }
            return;
        }
        let (r, plan) = ((*job.request).clone(), job.plan.clone());
        if matches!(&job.state,State::Failed(e) if e.kind==Kind::Local) {
            self.pending_download = Some(Pending {
                request: r,
                plan,
                retry: Some(id),
            });
            self.choose_directory(cx);
        } else {
            self.retry_resolved(id, r, plan, cx);
        }
    }
    pub(crate) fn all_tasks(&mut self, pause: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !pause && (self.busy() || self.batch.as_ref().is_some_and(Batch::is_active)) {
            self.warn("请先完成当前作品识别", cx);
            return;
        }
        self.resume_jobs.clear();
        if pause
            && self
                .batch
                .as_ref()
                .is_some_and(|b| b.is_active() || b.state == ImportState::Full)
        {
            self.pause_import(cx);
        }
        if pause
            && (matches!(self.deferred, Some(Intent::Retry(_)))
                || matches!(self.intent, Intent::Retry(_)))
        {
            self.stop_recovery();
        }
        for job in &mut self.queue.jobs {
            match &job.state {
                State::Running { signal, .. } if pause => signal.pause(),
                State::Waiting if pause => job.state = State::Paused("已暂停".into()),
                State::Paused(_) if !pause => {
                    if job.needs_page() {
                        if let Some(batch) = self.batch.as_mut() {
                            batch.state = ImportState::Paused;
                        }
                        self.resume_jobs.push_back(job.id);
                    } else {
                        job.state = State::Waiting;
                    }
                }
                _ => {}
            }
        }
        self.start();
        self.next_recovery(window, cx);
        self.taskbar.update(window, self.queue.summary());
        cx.notify();
    }
    fn next_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(id) = self.resume_jobs.pop_front() {
            if self
                .queue
                .job(id)
                .is_some_and(|j| matches!(j.state, State::Paused(_)))
            {
                self.retry(id, window, cx);
                break;
            }
        }
    }
    pub(crate) fn remove_record(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(i) = self
            .queue
            .jobs
            .iter()
            .position(|j| j.id == id && !j.state.unfinished())
        {
            if let Some(job) = self.queue.jobs.remove(i) {
                job.discard_part(&self.data);
            }
            if self.duplicate_id == Some(id) {
                self.duplicate = None;
                self.duplicate_id = None;
            }
            self.panel = Some(Panel::Downloads);
            self.check_local_copy(cx);
            self.persist();
            self.info("记录已移除，文件保留在原处", cx);
        }
    }
    pub(crate) fn clear_finished(&mut self, cx: &mut Context<Self>) {
        if !self.confirm_clear {
            self.confirm_clear = true;
            cx.notify();
            return;
        }
        self.confirm_clear = false;
        self.duplicate = None;
        self.duplicate_id = None;
        self.queue.jobs.retain(|j| {
            if j.state.unfinished() {
                true
            } else {
                j.discard_part(&self.data);
                false
            }
        });
        self.persist();
        self.local_probe = None;
        self.local_copy = false;
        self.info("记录已清除，已保存的文件仍在原处", cx);
    }
    pub(crate) fn busy(&self) -> bool {
        self.picking
            || self.validating
            || self.pending_download.is_some()
            || self.duplicate.is_some()
            || self.resolving.is_some()
            || self.closing
            || self.deferred.is_some()
    }
    pub(crate) fn set_filter(&mut self, f: Filter, cx: &mut Context<Self>) {
        self.filter = f;
        self.history_scroll
            .scroll_to_item_strict(0, ScrollStrategy::Top);
        self.confirm_clear = false;
        cx.notify();
    }

    pub(crate) fn check_local_copy(&mut self, cx: &mut Context<Self>) {
        self.local_copy = false;
        self.local_probe = None;
        let Some(preview) = &self.preview else {
            return;
        };
        if self.batch.is_some() {
            return;
        }
        let checks = self.queue.checks(&preview.aweme_id, Export::Work);
        if checks.is_empty() {
            return;
        }
        let id = preview.aweme_id.clone();
        self.local_probe = Some(cx.spawn(async move |this, cx| {
            smol::Timer::after(Duration::from_millis(220)).await;
            let answer = smol::unblock(move || checks.iter().any(|c| c.present())).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .preview
                    .as_ref()
                    .is_some_and(|work| work.aweme_id == id)
                {
                    this.local_copy = answer;
                    cx.notify();
                }
            });
        }));
    }
    pub(crate) fn refresh_choice(&mut self) {
        self.preview_choice = self.preview.as_ref().and_then(|p| {
            quality::rank(&p.variants, self.options.mode, p.duration)
                .first()
                .copied()
                .cloned()
        });
    }
    fn update_preview(&mut self, preview: Option<Preview>, cx: &mut Context<Self>) {
        let old = self.preview.as_ref();
        let changed = old.map(|p| (&p.aweme_id, &p.cover))
            != preview.as_ref().map(|p| (&p.aweme_id, &p.cover));
        let switched = old.map(|p| &p.aweme_id) != preview.as_ref().map(|p| &p.aweme_id);
        if switched
            && self.intent != Intent::Batch
            && self.duplicate.as_ref().is_some_and(|p| {
                preview
                    .as_ref()
                    .is_none_or(|v| p.request.aweme_id != v.aweme_id)
            })
        {
            self.duplicate = None;
            self.duplicate_id = None;
            if self.panel == Some(Panel::Quality) {
                self.panel = None;
            }
        }
        if switched
            && self
                .chosen
                .as_ref()
                .is_some_and(|r| preview.as_ref().is_none_or(|p| r.aweme_id != p.aweme_id))
            && self.duplicate.is_none()
        {
            self.chosen = None;
            if self.panel == Some(Panel::Quality) {
                self.panel = None;
            }
        }
        if switched && old.is_some() && self.intent != Intent::Batch && self.validating {
            self.validating = false;
            self.warn("当前作品已切换，已取消之前的操作", cx);
        }
        self.preview = preview;
        if switched {
            self.check_local_copy(cx);
        }
        self.refresh_choice();
        if changed {
            self.thumbnail = None;
            if let Some(s) = self.cover_signal.take() {
                s.cancel();
            }
            self.fetch_cover(cx);
        }
    }
    pub(crate) fn fetch_cover(&mut self, cx: &mut Context<Self>) {
        if self.background
            || self.batch.is_some()
            || self.cover_busy
            || self.closing
            || self.thumbnail.is_some()
        {
            return;
        }
        let Some(p) = self.preview.as_ref().filter(|p| !p.cover.is_empty()) else {
            return;
        };
        let work = p.aweme_id.clone();
        if let Some(i) = self.cover_cache.iter().position(|(id, _)| id == &work) {
            if let Some(entry) = self.cover_cache.remove(i) {
                self.thumbnail = Some(entry.1.clone());
                self.cover_cache.push_front(entry);
                return;
            }
        }
        let urls = p.cover.clone();
        let signal = Arc::new(network::Signal::default());
        self.cover_signal = Some(signal.clone());
        self.cover_busy = true;
        cx.spawn(async move |this, cx| {
            // At most one thumbnail operation. Rapid swipes discard superseded
            // requests before they use the network, without a DOM poll loop.
            smol::Timer::after(Duration::from_millis(300)).await;
            let stop = signal.clone();
            let image = if stop.check().is_ok() {
                smol::unblock(move || artwork::thumbnail(&urls, &stop)).await
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.cover_busy = false;
                if signal.check().is_err() {
                    this.fetch_cover(cx);
                    return;
                }
                if this.preview.as_ref().is_some_and(|p| p.aweme_id == work) {
                    if let Some(image) = image {
                        this.thumbnail = Some(image.clone());
                        this.cover_cache.push_front((work.clone(), image.clone()));
                        this.cover_cache.truncate(16);
                        for j in this
                            .queue
                            .jobs
                            .iter_mut()
                            .filter(|j| j.request.aweme_id == work && j.thumbnail.is_none())
                        {
                            j.thumbnail = Some(image.clone());
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    pub(crate) fn location(&mut self, href: String, window: &mut Window, cx: &mut Context<Self>) {
        if href.len() > 16_384 || web_url(&href).is_none() || self.current == href {
            return;
        }
        let same = navigation::work_id(&self.current)
            .is_some_and(|id| navigation::work_id(&href) == Some(id));
        if !same {
            if (self.resolving.is_some() || self.validating) && self.intent == Intent::Batch {
                self.hold_batch();
            }
            self.invalidate();
        }
        self.current = href;
        if !self.editing {
            self.sync_address(window, cx);
        }
    }
    fn ipc(&mut self, body: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(message) = serde_json::from_str::<ClientMessage>(body) else {
            return;
        };
        match message {
            ClientMessage::Location { href } => self.location(href, window, cx),
            ClientMessage::Address => self.focus_address(window, cx),
            ClientMessage::Panel { key } if key == "," => self.toggle(Panel::Settings, cx),
            ClientMessage::Panel { key } if key == "j" => self.toggle(Panel::Downloads, cx),
            ClientMessage::Preview {
                href,
                item,
                player_visible,
            } if href == self.current => {
                self.player_visible = player_visible;
                let preview = item
                    .and_then(Preview::sanitized)
                    .filter(|p| navigation::work_id(&href).is_none_or(|id| id == p.aweme_id));
                self.update_preview(preview, cx);
            }
            ClientMessage::Detail {
                token,
                href,
                aweme_id,
                photos,
            } if self.resolving == Some(token)
                && matches!(self.intent, Intent::Save | Intent::Choose) =>
            {
                self.resolving = None;
                let expected = self.expect.take();
                let Some(page) = feed_detail(
                    &self.current,
                    &href,
                    &aweme_id,
                    photos,
                    expected.as_deref(),
                    self.preview.as_ref().map(|p| p.aweme_id.as_str()),
                ) else {
                    self.problem_resolving("当前作品已切换，请在目标作品停稳后重试", cx);
                    return;
                };
                self.go(&page, window, cx);
                if self.loading {
                    self.feed_target = Some(aweme_id);
                    self.defer(self.intent, window, cx);
                    self.info("推荐页缺少完整地址，正在打开同一作品的详情…", cx);
                }
            }
            ClientMessage::Toast { token, message } if self.resolving == Some(token) => {
                self.resolving = None;
                self.expect = None;
                self.problem_resolving(&clip(&message, 120), cx);
            }
            ClientMessage::Download { token, request } if self.resolving == Some(token) => {
                self.resolving = None;
                match request.validate() {
                    Ok(request) => self.resolved(request, window, cx),
                    Err(e) => self.problem_resolving(e, cx),
                }
            }
            _ => {}
        }
    }
    pub(crate) fn handle(&mut self, event: AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser_failure.is_some()
            && matches!(
                event,
                AppEvent::Ipc(_)
                    | AppEvent::Loaded(_)
                    | AppEvent::Started(_)
                    | AppEvent::Blocked
                    | AppEvent::Navigate(_)
            )
        {
            return;
        }
        match event {
            AppEvent::BrowserFault(instance, fault) => {
                if instance != self.browser_instance || self.closing {
                    return;
                }
                self.browser_errors = self.browser_errors.saturating_add(1);
                self.recent_fault = Some(fault);
                if fault.page_lost() {
                    self.invalidate();
                    self.deferred = None;
                    self.feed_target = None;
                    self.resume_jobs.clear();
                    if self.batch.is_some() {
                        self.hold_batch();
                    }
                    self.loading = false;
                    self.webview = None;
                    self.browser_failure = Some(format!(
                        "{}。已经加入的下载会继续，恢复后可重新打开作品。",
                        fault.label()
                    ));
                    self.warn("网页已中断，点击「恢复网页」继续浏览", cx);
                } else if fault == desktop::BrowserFault::Gpu {
                    if self.software_mode {
                        self.warn("网页图形进程已退出，若显示异常请刷新网页", cx);
                    } else {
                        self.warn(
                            "网页图形进程已退出，若反复黑屏可在「通用」启用网页兼容模式",
                            cx,
                        );
                    }
                } else {
                    self.warn("网页响应较慢，请稍候或刷新。下载仍在后台进行", cx);
                }
            }
            AppEvent::QueueChanged => {}
            AppEvent::LibraryError => self.warn("无法写入历史或偏好，本次设置可能无法保留", cx),
            AppEvent::Ipc(body) => self.ipc(&body, window, cx),
            AppEvent::Navigate(url) => {
                if self.deferred.is_some() {
                    self.go(&url, window, cx);
                } else {
                    self.navigate(&url, window, cx);
                }
            }
            AppEvent::Accelerator(key) => {
                if key == Shortcut::Address {
                    self.focus_address(window, cx);
                    return;
                }
                if let Some(w) = &self.webview {
                    let generation = self.generation;
                    let tx = self.tx.clone();
                    let js = r#"(()=>{let el=document.activeElement;while(el?.shadowRoot?.activeElement)el=el.shadowRoot.activeElement;return !el?.closest('input,textarea,select,iframe,[contenteditable]:not([contenteditable="false"]),[role="textbox"]')})()"#;
                    let _ = w
                        .read(cx)
                        .raw()
                        .evaluate_script_with_callback(js, move |s| {
                            if s == "true" {
                                let _ = tx.try_send(AppEvent::Confirmed(key, generation));
                            }
                        });
                }
            }
            AppEvent::Confirmed(key, generation) => {
                if generation == self.generation {
                    self.shortcut(key, window, cx);
                }
            }
            AppEvent::CapacityAvailable => self.resume_import_if_ready(window, cx),
            AppEvent::AdvanceBatch(serial) => {
                if self.counter == serial && self.batch.as_ref().is_some_and(Batch::is_active) {
                    self.next_link(window, cx);
                }
            }
            AppEvent::Started(url) => {
                if web_url(&url).is_some() {
                    if (self.resolving.is_some() || self.validating) && self.intent == Intent::Batch
                    {
                        self.hold_batch();
                    }
                    self.invalidate();
                    self.loading = true;
                    self.location(url, window, cx);
                }
            }
            AppEvent::Loaded(url) => {
                if web_url(&url).is_none() {
                    if self.deferred.is_some() {
                        self.hold_batch();
                        self.resume_jobs.clear();
                    }
                    self.loading = false;
                    self.warn("网页加载失败，请检查网络并刷新", cx);
                    return;
                }
                self.location(url, window, cx);
                if self.loading
                    && !self.warning
                    && self.resolving.is_none()
                    && self.queue.pending() == 0
                {
                    self.info("打开作品后，点击「下载当前作品」", cx);
                }
                self.loading = false;
                if let Some(intent) = self.deferred {
                    let target = navigation::work_id(&self.current);
                    if matches!(intent, Intent::Save | Intent::Choose) {
                        let pinned = self.feed_target.take();
                        if pinned.is_none() || target != pinned {
                            self.problem_resolving("详情页与当前作品不一致，已停止下载", cx);
                            return;
                        }
                    }
                    let expected = match intent {
                        Intent::Batch => self.batch.as_ref().and_then(|b| b.target.clone()),
                        Intent::Retry(id) => self.queue.job(id).map(|j| j.request.aweme_id.clone()),
                        _ => None,
                    };
                    if let Some(id) = target.filter(|id| expected.as_ref().is_none_or(|w| w == id))
                    {
                        if intent == Intent::Batch {
                            if let Some(batch) = self.batch.as_mut() {
                                batch.target = Some(id);
                            }
                        }
                        self.deferred = None;
                        self.resolve(intent, window, cx);
                    }
                }
            }
            AppEvent::Blocked => self.warn("仅支持抖音网页，请使用顶部按钮保存作品", cx),
            AppEvent::Progress {
                id,
                detail,
                fraction,
                rate,
            } => {
                if let Some(job) = self.queue.job_mut(id) {
                    if let State::Running {
                        detail: text,
                        fraction: ratio,
                        rate: current_rate,
                        ..
                    } = &mut job.state
                    {
                        *text = detail;
                        *ratio = fraction;
                        *current_rate = rate;
                    }
                }
            }
            AppEvent::Finished { id, result } => {
                let limited = matches!(&result,Err(p) if p.kind==Kind::Limited);
                self.queue.finish(id, result);
                if limited {
                    self.queue.hold_waiting();
                    self.resume_jobs.clear();
                    if self
                        .batch
                        .as_ref()
                        .is_some_and(|b| b.completed() == b.total)
                    {
                        self.next_link(window, cx);
                    } else if self.batch.is_some() {
                        self.hold_batch();
                        if let Some(batch) = &mut self.batch {
                            batch.state = ImportState::Limited;
                        }
                        self.counter = self.counter.wrapping_add(1);
                    }
                }
                if self
                    .queue
                    .job(id)
                    .is_some_and(|j| matches!(j.state, State::Cancelled))
                {
                    if let Some(job) = self.queue.job(id) {
                        job.discard_part_now(&self.data);
                    }
                }
                if self.closing {
                    self.persist();
                    if self.queue.active() == 0 {
                        cx.quit();
                    }
                    return;
                }
                if let Some(job) = self.queue.job(id) {
                    let title = clip(job.title(), 27);
                    let detail = job.state.detail();
                    let file = matches!(job.state, State::Saved(_));
                    if file
                        && job.plan.export == Export::Work
                        && self
                            .preview
                            .as_ref()
                            .is_some_and(|p| p.aweme_id == job.request.aweme_id)
                    {
                        self.local_probe = None;
                        self.local_copy = true;
                    }
                    let failed = matches!(job.state, State::Failed(_));
                    let warning = matches!(&job.state,State::Saved(s) if s.warning.is_some());
                    if let State::Failed(problem) = &job.state {
                        self.last_error = Some(problem.kind);
                    }
                    if self.options.notify && (file || failed) && !window.is_window_active() {
                        self.tray.notify(file);
                    }
                    if failed || warning {
                        self.warn(format!("{title} · {detail}"), cx);
                    } else if file {
                        self.info(format!("已保存 · {title} · {detail}"), cx);
                        self.last_saved = Some(id);
                    } else {
                        self.info(format!("{title} · {detail}"), cx);
                    }
                }
                self.start();
                self.resume_import_if_ready(window, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::feed_detail;

    #[test]
    fn recommendation_fallback_is_bound_to_the_request_and_never_recursive() {
        let href = "https://www.douyin.com/?recommend=1";
        let id = "7300000000000000002";
        assert_eq!(
            feed_detail(href, href, id, false, Some(id), Some(id)),
            Some(format!("https://www.douyin.com/video/{id}"))
        );
        assert_eq!(
            feed_detail(href, href, id, true, None, None),
            Some(format!("https://www.douyin.com/note/{id}"))
        );
        for invalid in ["", "0", "123/other", "3?next=7", "https://outside.invalid/"] {
            assert!(feed_detail(href, href, invalid, false, None, None).is_none());
        }
        for other in [
            "https://www.douyin.com/video/123",
            "https://www.douyin.com/?modal_id=123",
            "https://live.douyin.com/",
            "https://www.douyin.com.evil.invalid/",
            "http://www.douyin.com/",
        ] {
            assert!(feed_detail(other, other, id, false, None, None).is_none());
            assert!(feed_detail(href, other, id, false, None, None).is_none());
        }
        assert!(feed_detail(href, href, id, false, Some("7"), None).is_none());
        assert!(feed_detail(href, href, id, false, None, Some("7")).is_none());
    }
}

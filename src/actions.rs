use super::*;
use std::io::Read;

fn newer(value: &str) -> Option<(u32, u32, u32)> {
    let mut v = value.trim_start_matches('v').split('.');
    let n = (
        v.next()?.parse().ok()?,
        v.next()?.parse().ok()?,
        v.next()?.parse().ok()?,
    );
    v.next().is_none().then_some(n)
}
fn release() -> Result<String, String> {
    let result = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .redirects(0)
        .build()
        .get("https://api.github.com/repos/LZZLHY/DouyinDesk/releases/latest")
        .set(
            "User-Agent",
            concat!("DouyinDesk/", env!("CARGO_PKG_VERSION")),
        )
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| "暂时无法连接 GitHub，请稍后重试".to_owned())?;
    if result.status() != 200 {
        return Err("未取得正式发行信息".into());
    }
    let json: serde_json::Value = serde_json::from_reader(result.into_reader().take(512 * 1024))
        .map_err(|_| "发行信息格式无效")?;
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .filter(|s| s.len() < 32 && newer(s).is_some())
        .ok_or("发行版本无法识别")?;
    Ok(tag.to_owned())
}
fn read_text(path: &Path) -> Result<String, &'static str> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
        || !path.is_file()
    {
        return Err("请选择 UTF-8 编码的 TXT 文件");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(256 * 1024 + 1).read_to_end(&mut bytes))
        .map_err(|_| "无法读取文本文件")?;
    if bytes.len() > 256 * 1024 {
        return Err("文件过大，请使用小于 256 KB 的 TXT 文件");
    }
    String::from_utf8(bytes)
        .map(|s| s.trim_start_matches('\u{feff}').to_owned())
        .map_err(|_| "文件应使用 UTF-8 编码")
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum FileAction {
    Open,
    Copy,
    Reveal,
    Directory,
}
impl AppView {
    /// Network shares and sleeping volumes can block metadata calls. Resolve
    /// them off the render thread, then dispatch only the UI-bound Shell work.
    pub(crate) fn file_action(
        &mut self,
        path: PathBuf,
        action: FileAction,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let p = path.clone();
            let result = smol::unblock(move || {
                let meta =
                    std::fs::metadata(&p).map_err(|_| "文件或目录已移动，或存储设备暂时不可用")?;
                if !meta.is_dir() && (!meta.is_file() || !library::safe_file(&p)) {
                    return Err("无法打开这个文件类型");
                }
                if matches!(action, FileAction::Directory) && !meta.is_dir() {
                    return Err("下载目录已不可用");
                }
                if matches!(action, FileAction::Open | FileAction::Directory) {
                    open::that_detached(&p)
                        .map_err(|_| "无法启动关联程序，请在资源管理器中打开")?;
                }
                Ok(())
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(reason) = result {
                    this.warn(reason, cx);
                    return;
                }
                match action {
                    FileAction::Copy => {
                        if crate::file_copy::copy(&path).is_ok() {
                            this.info("已复制文件，可在资源管理器中粘贴", cx);
                        } else {
                            this.warn("剪贴板暂不可用，请定位文件后复制", cx);
                        }
                    }
                    FileAction::Reveal => cx.reveal_path(&path),
                    _ => {}
                }
            });
        })
        .detach();
    }
    pub(crate) fn option(&mut self, apply: impl FnOnce(&mut Options), cx: &mut Context<Self>) {
        let (tray, notify, old_workers) =
            (self.options.tray, self.options.notify, self.options.workers);
        let prior_mode = self.options.mode;
        apply(&mut self.options);
        if prior_mode != self.options.mode {
            self.refresh_choice();
        }
        if self.writer.is_none() && !fixture_mode() && (self.options.history || self.options.resume)
        {
            self.options.history = false;
            self.options.resume = false;
            self.warn("历史记录不可用，本窗口仅保留本次任务", cx);
        }
        if (tray, notify) != (self.options.tray, self.options.notify)
            && !self.tray.configure(self.options.tray, self.options.notify)
        {
            self.options.tray = tray;
            self.options.notify = notify;
            self.warn("暂时无法启用系统托盘，请稍后再试", cx);
        }
        if old_workers != self.options.workers {
            self.start();
        } else {
            self.persist();
        }
        cx.notify();
    }
    pub(crate) fn use_template(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.trim().to_string();
        if !naming::valid_template(&value) {
            self.warn("请使用有效的文件名变量，不能包含路径或特殊符号", cx);
            return;
        }
        self.pattern
            .update(cx, |s, cx| s.set_value(value.clone(), window, cx));
        self.options.template = value;
        self.persist();
        self.info("已更新文件命名方式", cx);
    }
    pub(crate) fn shortcut(&mut self, key: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.picker_owner.showing() {
            return;
        }
        match key {
            Shortcut::Address => self.focus_address(window, cx),
            Shortcut::Download => self.request_download(window, cx),
            Shortcut::Quality => self.request_as(Intent::Choose, window, cx),
            Shortcut::Settings => self.toggle(Panel::Settings, cx),
            Shortcut::Downloads => self.toggle(Panel::Downloads, cx),
            Shortcut::Refresh if self.browser_failure.is_some() => {
                let url = self.current.clone();
                self.reconnect(&url, window, cx);
            }
            Shortcut::Refresh | Shortcut::Back | Shortcut::Forward => {
                self.stop_import();
                self.sync_address(window, cx);
                self.invalidate();
                if let Some(view) = &self.webview {
                    let raw = view.read(cx).raw();
                    let result = match key {
                        Shortcut::Back => raw.go_back(),
                        Shortcut::Forward => raw.go_forward(),
                        _ => raw.reload(),
                    };
                    if result.is_err() {
                        self.warn("网页导航暂不可用", cx);
                    } else if key == Shortcut::Refresh {
                        self.loading = true;
                        self.info("正在刷新…", cx);
                    }
                }
            }
        }
    }
    pub(crate) fn open_url(&mut self, link: &'static str, cx: &mut Context<Self>) {
        if open::that_detached(link).is_err() {
            self.warn("无法打开默认浏览器", cx);
        }
    }
    pub(crate) fn update_check(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.update_message = Some("正在查询 GitHub 正式版…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = smol::unblock(release).await;
            let _ = this.update(cx, |this, cx| {
                this.checking = false;
                this.update_message = Some(match result {
                    Ok(tag) => {
                        let available = newer(&tag) > newer(env!("CARGO_PKG_VERSION"));
                        this.last_version = Some(tag.clone());
                        if available {
                            format!("有新版本 {tag}，请查看更新说明")
                        } else {
                            format!("当前版本无需更新 · 公开版 {tag}")
                        }
                    }
                    Err(e) => e,
                });
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn diagnostics(&mut self, cx: &mut Context<Self>) {
        let dir = self.dir.clone();
        let version = wry::webview_version().unwrap_or_else(|_| "不可用".into());
        let integrity = match runtime::integrity_rid() {
            Some(n) if n < 0x2000 => "低",
            Some(n) if n < 0x3000 => "普通",
            Some(_) => "高",
            _ => "未知",
        };
        let quality = self.preview.as_ref().map_or(0, |p| p.variants.len());
        let state = if self.preview.as_ref().is_some_and(|p| p.needs_detail) {
            "已定位，需读取详情"
        } else if self.preview.is_some() {
            "已识别"
        } else if self.player_visible {
            "已找到播放器，作品未确认"
        } else {
            "等待作品"
        };
        let err = self
            .last_error
            .map(|k| format!("{k:?}"))
            .unwrap_or_else(|| "无".into());
        let rendering = if self.software_mode {
            "兼容模式"
        } else {
            "默认"
        };
        let failures = self.browser_errors;
        let fault = self.recent_fault.map(|f| f.label()).unwrap_or("无");
        self.diag = Some("正在检查目录和应用环境…".into());
        cx.spawn(async move|this,cx|{
            let result=smol::unblock(move||match dir{
                None=>"尚未设置".to_string(),
                Some(d)=>match download::check_save_path(&d){
                    Ok(())=>format!("可写{}",download::free_space(&d).map(|n|format!(" · 剩余 {}",quality::size(n))).unwrap_or_default()),
                    Err(e)=>format!("不可写（系统错误 {}）",e.raw_os_error().unwrap_or(0))
                }
            }).await;
            let _=this.update(cx,|this,cx|{
                this.diag=Some(format!("DouyinDesk {} · Windows x64\nWebView2 {version} · {rendering}\n网页异常 {failures} 次 · 最近一次 {fault}\n完整性级别 {integrity}\n下载目录 {result}\n{state} · {quality} 个视频来源\n最近错误类别 {err}",env!("CARGO_PKG_VERSION")));
                cx.notify();
            });
        }).detach();
    }
    pub(crate) fn copy_text(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.info("已复制到剪贴板", cx);
    }
    /// Setting a GPUI input programmatically does not emit InputEvent::Change.
    pub(crate) fn show_import_text(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.batch.is_some() {
            self.panel = Some(Panel::Import);
            self.warn("请先暂停并停止当前导入，再更换链接", cx);
            return;
        }
        if value.len() > 256 * 1024 {
            self.warn("请导入不超过 256 KB 的链接文本", cx);
            return;
        }
        self.import_page = 0;
        self.links
            .update(cx, |s, cx| s.set_value(value, window, cx));
        self.panel = Some(Panel::Import);
        self.review_input(cx);
        cx.notify();
    }
    pub(crate) fn paste_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let clipboard = cx.read_from_clipboard_async();
        let generation = self.generation;
        let draft = self.address.read(cx).value();
        cx.spawn_in(window, async move |this, cx| {
            let value = clipboard
                .await
                .ok()
                .flatten()
                .and_then(|item| item.text())
                .unwrap_or_default();
            let _ = this.update_in(cx, |this, w, cx| {
                if this.generation != generation
                    || this.address.read(cx).value() != draft
                    || this.closing
                {
                    return;
                }
                if value.trim().is_empty() {
                    this.warn("剪贴板未包含文本，请复制作品链接", cx);
                    return;
                }
                this.open_text(&value, w, cx);
            });
        })
        .detach();
    }
    pub(crate) fn drop_links(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() || self.batch.is_some() {
            return;
        }
        let [path] = paths else {
            self.warn("请每次拖入一个 TXT 文件", cx);
            return;
        };
        let path = path.clone();
        let previous = self.links.read(cx).value();
        cx.spawn_in(window, async move |this, cx| {
            let result = smol::unblock(move || read_text(&path)).await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(value)
                    if this.panel == Some(Panel::Import)
                        && this.links.read(cx).value() == previous
                        && this.batch.is_none() =>
                {
                    this.show_import_text(value, w, cx)
                }
                Ok(_) => {}
                Err(msg) => this.warn(msg, cx),
            });
        })
        .detach();
    }
    pub(crate) fn import_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let file = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择作品链接 TXT".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = file.await else {
                return;
            };
            let _ = this.update_in(cx, |this, w, cx| this.drop_links(&paths, w, cx));
        })
        .detach();
    }
    pub(crate) fn review_input(&mut self, cx: &mut Context<Self>) {
        self.import_review = Ok(navigation::LinkReview::default());
        cx.notify();
        self.import_timer = Some(cx.spawn(async move |this, cx| {
            smol::Timer::after(Duration::from_millis(115)).await;
            let _ = this.update(cx, |this, cx| {
                let value = this.links.read(cx).value();
                this.import_review = if value.trim().is_empty() {
                    Ok(navigation::LinkReview::default())
                } else {
                    navigation::review_links(&value)
                };
                cx.notify();
            });
        }));
    }
    pub(crate) fn import(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.batch.is_some() {
            return;
        }
        let links = match navigation::work_links(text) {
            Ok(l) => l,
            Err(e) => {
                self.warn(e, cx);
                return;
            }
        };
        self.batch = Some(Batch::new(links));
        self.next_link(window, cx);
    }
    pub(crate) fn stop_import(&mut self) {
        self.feed_target = None;
        if self.batch.is_some() {
            self.counter = self.counter.wrapping_add(1);
            self.validating = false;
        }
        self.resume_jobs.clear();
        if self.deferred.is_some() || matches!(self.intent, Intent::Batch | Intent::Retry(_)) {
            self.resolving = None;
            self.expect = None;
            self.intent = Intent::Save;
        }
        self.deferred = None;
        self.batch = None;
    }
    pub(crate) fn pause_import(&mut self, cx: &mut Context<Self>) {
        if self.picking || self.pending_download.is_some() {
            return;
        }
        if let Some(batch) = self.batch.as_mut() {
            batch.state = ImportState::Paused;
            self.deferred = None;
            self.resolving = None;
            self.expect = None;
            self.validating = false;
            self.counter = self.counter.wrapping_add(1);
            self.info("已暂停导入，队列内的下载继续进行", cx);
        }
    }
    pub(crate) fn hold_batch(&mut self) {
        self.feed_target = None;
        self.deferred = None;
        self.validating = false;
        self.resolving = None;
        self.expect = None;
        if let Some(batch) = &mut self.batch {
            batch.state = ImportState::NeedsAttention;
            self.panel = Some(Panel::Import);
        }
    }
    pub(crate) fn defer(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        self.deferred = Some(intent);
        self.counter += 1;
        let serial = self.counter;

        cx.spawn_in(window, async move |this, cx| {
            smol::Timer::after(Duration::from_secs(18)).await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.counter == serial && this.deferred == Some(intent) {
                    this.hold_batch();
                    this.resume_jobs.clear();
                    this.warn("作品页未就绪，请完成网页验证或手动打开作品", cx);
                }
            });
        })
        .detach();
    }
    pub(crate) fn advance_batch(
        &mut self,
        success: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(batch) = self.batch.as_mut() {
            batch.mark(success);
            self.next_link(window, cx);
        }
    }
    pub(crate) fn resume_import_if_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing || self.busy() {
            return;
        }
        if self
            .batch
            .as_ref()
            .is_some_and(|b| b.ready(self.queue.has_capacity()))
        {
            self.next_link(window, cx);
        }
    }
    pub(crate) fn next_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(batch) = self.batch.as_mut() else {
            return;
        };
        if batch.completed() == batch.total {
            let message = format!("已加入 {} 项，跳过 {} 项", batch.successes, batch.skipped);
            self.stop_import();
            self.check_local_copy(cx);
            self.fetch_cover(cx);
            self.import_page = 0;
            if self.panel == Some(Panel::Import) {
                self.panel = Some(Panel::Downloads);
            }
            self.links.update(cx, |s, cx| s.set_value("", window, cx));
            self.import_review = Ok(navigation::LinkReview::default());
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
            self.query.clear();
            self.set_filter(queue::Filter::All, cx);
            self.info(message, cx);
            return;
        }
        let Some(link) = batch.prepare(self.queue.has_capacity()) else {
            self.info("队列已满，有空位时将自动继续导入", cx);
            return;
        };
        self.go(&link, window, cx);
        if self.loading {
            self.defer(Intent::Batch, window, cx);
        } else {
            self.hold_batch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{newer, read_text, Path};
    #[test]
    fn checked_version_numbers_are_compared_numerically() {
        assert!(newer("v0.10.1") > newer("0.9.8"));
        for bad in ["0.3", "v1.3.0-beta", "1.2.3/other", "1.2.3.4"] {
            assert!(newer(bad).is_none());
        }
    }
    #[test]
    fn import_is_limited_to_utf8_text() {
        let tmp = crate::test_dir();
        let file = tmp.path().join("list.txt");
        std::fs::write(&file, "\u{feff}one").unwrap();
        assert_eq!(read_text(&file).unwrap(), "one");
        std::fs::write(&file, [0xff; 12]).unwrap();
        assert!(read_text(&file).is_err());
        assert!(read_text(Path::new("file.exe")).is_err());
    }
}

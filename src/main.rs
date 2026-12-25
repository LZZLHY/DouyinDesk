#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod album;
mod artwork;
mod batch;
mod desktop;
mod download;
mod file_copy;
#[cfg(feature = "ui-fixtures")]
mod fixtures;
mod library;
mod media;
mod naming;
mod navigation;
mod network;
mod quality;
mod resume;
mod transfer;
use desktop::Shortcut;
use library::{Library, Options, Plan};
use quality::{DownloadRequest, Export, Mode, Preview};
use std::{collections::VecDeque, sync::Arc};
mod picker;
mod queue;
mod runtime;
mod settings;
mod ui;

use gpui_kit::{
    component::input::{InputEvent, InputState, TextareaState},
    *,
};
use gpui_webview::WebView;
use navigation::{parse_address, web_url, HOME};
use queue::{Queue, State};
use serde::Deserialize;
use settings::Settings;
use smol::channel::Sender;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const APP_TITLE: &str = "DouyinDesk  ·  抖音原画下载器";
const INJECT_JS: &str = include_str!("inject.js");

fn clip(text: &str, limit: usize) -> String {
    let mut chars = text.trim().chars();
    let mut out: String = chars
        .by_ref()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClientMessage {
    Location {
        href: String,
    },
    Address,
    Panel {
        key: String,
    },
    Preview {
        href: String,
        item: Option<Preview>,
        #[serde(default)]
        player_visible: bool,
    },
    Detail {
        token: u64,
        href: String,
        aweme_id: String,
        photos: bool,
    },
    Toast {
        token: u64,
        message: String,
    },
    Download {
        token: u64,
        #[serde(flatten)]
        request: DownloadRequest,
    },
}

enum AppEvent {
    LibraryError,
    BrowserFault(usize, desktop::BrowserFault),
    Started(String),
    AdvanceBatch(u64),
    CapacityAvailable,
    QueueChanged,
    Accelerator(Shortcut),
    Confirmed(Shortcut, u64),
    Ipc(String),
    Navigate(String),
    Loaded(String),
    Blocked,
    Progress {
        id: usize,
        detail: String,
        fraction: Option<f32>,
        rate: u64,
    },
    Finished {
        id: usize,
        result: network::Result<download::Saved>,
    },
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Panel {
    Downloads,
    Settings,
    Quality,
    Import,
    About,
    Task(usize),
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Intent {
    #[default]
    Save,
    Choose,
    Retry(usize),
    Batch,
}
struct Pending {
    request: DownloadRequest,
    plan: Plan,
    retry: Option<usize>,
}
use batch::{Batch, ImportState};

struct AppView {
    // The native child must be released before its WebContext.
    webview: Option<Entity<WebView>>,
    _context: Option<wry::WebContext>,
    startup_error: Option<String>,
    browser_failure: Option<String>,
    browser_instance: usize,
    browser_errors: u32,
    recent_fault: Option<desktop::BrowserFault>,
    software_mode: bool,
    data: PathBuf,
    dir: Option<PathBuf>,
    system_downloads: Option<PathBuf>,
    folder_problem: Option<settings::FolderProblem>,
    pending_download: Option<Pending>,
    options: Options,
    writer: Option<library::Writer>,
    tray: desktop::Tray,
    taskbar: desktop::Taskbar,
    background: bool,
    filter: queue::Filter,
    search: Entity<InputState>,
    pattern: Entity<InputState>,
    links: Entity<TextareaState>,
    history_scroll: UniformListScrollHandle,
    query: String,
    message_timer: Option<Task<()>>,
    preview_choice: Option<quality::Candidate>,
    local_probe: Option<Task<()>>,
    local_copy: bool,
    cover_cache: VecDeque<(String, Arc<Image>)>,
    validating: bool,
    intent: Intent,
    generation: u64,
    expect: Option<String>,
    preview: Option<Preview>,
    player_visible: bool,
    thumbnail: Option<Arc<Image>>,
    cover_signal: Option<Arc<network::Signal>>,
    cover_busy: bool,
    chosen: Option<DownloadRequest>,
    duplicate: Option<Pending>,
    duplicate_id: Option<usize>,
    deferred: Option<Intent>,
    feed_target: Option<String>,
    batch: Option<Batch>,
    import_review: Result<navigation::LinkReview, &'static str>,
    import_timer: Option<Task<()>>,
    import_page: usize,
    resume_jobs: VecDeque<usize>,
    update_message: Option<String>,
    diag: Option<String>,
    checking: bool,
    last_version: Option<String>,
    last_error: Option<network::Kind>,
    confirm_clear: bool,
    settings_tab: usize,
    last_saved: Option<usize>,
    preference_error: Option<String>,
    path_input: Entity<InputState>,
    address: Entity<InputState>,
    current: String,
    editing: bool,
    loading: bool,
    panel: Option<Panel>,
    status: String,
    warning: bool,
    picking: bool,
    picker_owner: picker::Owner,
    resolving: Option<u64>,
    counter: u64,
    queue: Queue,
    closing: bool,
    tx: Sender<AppEvent>,
    _inbox: Task<()>,
}

fn browser(
    data: &Path,
    address: &str,
    software_mode: bool,
    instance: usize,
    tx: &Sender<AppEvent>,
    window: &mut Window,
    cx: &mut App,
) -> Result<(Entity<WebView>, wry::WebContext), String> {
    let mut context = wry::WebContext::new(Some(data.join("WebView2")));
    let (ipc, navigate, load, popup, blocked) =
        (tx.clone(), tx.clone(), tx.clone(), tx.clone(), tx.clone());
    let builder = wry::WebViewBuilder::new_with_web_context(&mut context);
    let builder = if software_mode {
        use wry::WebViewBuilderExtWindows;
        builder.with_additional_browser_args(
            "--disable-gpu --autoplay-policy=no-user-gesture-required",
        )
    } else {
        builder
    };
    #[cfg(feature = "ui-fixtures")]
    let builder = if fixtures::web_mode() {
        builder
    } else {
        builder.with_url(address)
    };
    #[cfg(not(feature = "ui-fixtures"))]
    let builder = builder.with_url(address);
    let builder = builder
        .with_initialization_script(INJECT_JS)
        .with_incognito(false)
        .with_autoplay(true)
        .with_devtools(debug_port().is_some() || cfg!(debug_assertions))
        .with_background_color((22, 24, 35, 255))
        .with_ipc_handler(move |request| {
            if request.body().len() <= 2 * 1024 * 1024
                && web_url(&request.uri().to_string()).is_some_and(|url| url.scheme() == "https")
            {
                let _ = ipc.try_send(AppEvent::Ipc(request.into_body()));
            }
        })
        .with_navigation_handler(move |value| {
            let Some(url) = web_url(&value) else {
                if value.starts_with("https://") || value.starts_with("http://") {
                    let _ = navigate.try_send(AppEvent::Blocked);
                }
                return false;
            };
            if let Some(desktop) = navigation::desktop_video(&url) {
                let _ = navigate.try_send(AppEvent::Navigate(desktop));
                return false;
            }
            if url.scheme() == "http" {
                if let Ok(secure) = parse_address(&value) {
                    let _ = navigate.try_send(AppEvent::Navigate(secure));
                }
                return false;
            }
            true
        })
        .with_on_page_load_handler(move |event, url| {
            let _ = load.try_send(match event {
                wry::PageLoadEvent::Finished => AppEvent::Loaded(url),
                _ => AppEvent::Started(url),
            });
        })
        .with_new_window_req_handler(move |url, _| {
            let event = if web_url(&url).is_some() {
                AppEvent::Navigate(url)
            } else {
                AppEvent::Blocked
            };
            let _ = popup.try_send(event);
            wry::NewWindowResponse::Deny
        })
        .with_download_started_handler(move |_, _| {
            let _ = blocked.try_send(AppEvent::Blocked);
            false
        });
    let view = WebView::build(builder, window, cx)
        .map_err(|_| "无法启动网页。请检查 Microsoft Edge WebView2 运行时是否已安装，并确认应用数据目录可写。".to_string())?;
    #[cfg(feature = "ui-fixtures")]
    if fixtures::web_mode() {
        fixtures::offline_page(view.raw()).map_err(|e| e.to_string())?;
    }
    let _ = desktop::accelerators(view.raw(), tx.clone());
    let _ = desktop::watch_browser(view.raw(), tx.clone(), instance);
    Ok((cx.new(|_| view), context))
}

impl AppView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        profile: std::io::Result<PathBuf>,
        library: std::io::Result<Library>,
        lease: Option<std::fs::File>,
    ) -> Self {
        let (tx, rx) = smol::channel::bounded(128);
        let mut startup_error = None;
        let data = profile.unwrap_or_else(|error| {
            startup_error = Some(format!(
                "无法打开本机账号数据目录。请检查文件夹权限后重新启动。{error}"
            ));
            PathBuf::new()
        });
        let mut status = "正在打开抖音…".to_string();
        let mut warning = false;
        if runtime::low() {
            status = runtime::LOW_MESSAGE.to_owned();
            warning = true;
        }
        let writer = if startup_error.is_none() && library.is_ok() {
            lease.map(|file| library::Writer::new(&data, tx.clone(), file))
        } else {
            None
        };
        let Library {
            mut options,
            mut records,
        } = library.unwrap_or_else(|_| {
            warning = true;
            status = "本地记录无法读取，已保留原文件，本次仅使用临时设置".into();
            Library::default()
        });
        if writer.is_none() {
            if !warning {
                warning = true;
                status = "此配置的记录正在使用中，本窗口仅保留会话内任务".into();
            }
            options.history = false;
            options.resume = false;
            records.clear();
        }
        let queue = Queue::restore(records);
        if !warning && queue.pending() > 0 {
            status = format!("有 {} 个未完成的任务，请在下载列表中继续", queue.pending());
        }
        ui::caption(window);
        let mut tray = desktop::Tray::new(window);
        if !tray.configure(options.tray, options.notify) {
            warning = true;
            status = "系统托盘不可用，窗口将正常最小化".into();
        }
        let mut browser_failure = None;
        let software_mode = options.software_rendering
            || std::env::args_os()
                .skip(1)
                .any(|arg| arg == "--software-rendering");
        let mut dir = None;
        let (mut webview, mut context) = (None, None);
        if startup_error.is_none() {
            dir = match settings::download_override() {
                Some(path) => {
                    let _ = std::fs::create_dir_all(&path);
                    Some(path)
                }
                None => match Settings::load(&data) {
                    Ok(s) => s.download_dir,
                    Err(_) => {
                        status = "无法读取设置，请重新选择下载目录".into();
                        warning = true;
                        None
                    }
                },
            };
            if !fixture_mode() {
                match browser(&data, HOME, software_mode, 1, &tx, window, cx) {
                    Ok((view, ctx)) => {
                        webview = Some(view);
                        context = Some(ctx);
                    }
                    Err(message) => {
                        browser_failure = Some(message);
                        warning = true;
                        status = "网页暂不可用，仍可查看下载和设置".into();
                    }
                }
            }
        }

        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入抖音网址或粘贴分享文案")
                .validate(|s, _| s.len() <= 16_384)
        });
        cx.subscribe_in(
            &address,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.editing = true;
                    cx.notify();
                }
                InputEvent::Focus => input.update(cx, |state, cx| state.select_all(window, cx)),
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Blur => {}
            },
        )
        .detach();

        let path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("粘贴已有文件夹的完整路径")
                .validate(|s, _| s.len() <= 32_767)
        });
        cx.subscribe_in(
            &path_input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit_path(window, cx),
                InputEvent::Focus => input.update(cx, |s, cx| s.select_all(window, cx)),
                _ => {}
            },
        )
        .detach();

        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索作者、标题或作品 ID")
                .validate(|s, _| s.len() <= 512)
        });
        cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.query = input.read(cx).value().trim().to_lowercase();
                this.history_scroll
                    .scroll_to_item_strict(0, ScrollStrategy::Top);
                this.confirm_clear = false;
                cx.notify();
            }
        })
        .detach();
        let pattern = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("自定义文件名")
                .default_value(options.template.clone())
                .validate(|s, _| s.chars().count() <= 160)
        });
        cx.subscribe_in(
            &pattern,
            window,
            |this, input, event: &InputEvent, w, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    let value = input.read(cx).value().to_string();
                    this.use_template(value, w, cx);
                }
                _ => {}
            },
        )
        .detach();
        let links = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(4)
                .placeholder("粘贴作品链接或分享文案，每行一条")
        });
        cx.subscribe(&links, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.import_page = 0;
                this.review_input(cx);
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window
            .observe_window_appearance(move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.options.appearance == library::Appearance::System {
                        ui::theme(this.options.appearance, Some(window), cx);
                    }
                });
            })
            .detach();
        cx.observe_window_visibility(window, |this, visibility, window, cx| {
            let hidden = !visibility.is_visible();
            if hidden == this.background {
                return;
            }
            this.background = hidden;
            if let Some(w) = &this.webview {
                desktop::background(w.read(cx).raw(), hidden);
            }
            if hidden {
                this.cover_cache.clear();
                if let Some(signal) = this.cover_signal.take() {
                    signal.cancel();
                }
            } else {
                this.check_local_copy(cx);
                this.fetch_cover(cx);
                this.taskbar.update(window, this.queue.summary());
                cx.notify();
            }
        })
        .detach();
        let inbox = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this
                    .update_in(cx, |view, window, cx| {
                        view.handle(event, window, cx);
                        // A burst of worker, page and thumbnail events needs one paint.
                        // Bound the batch to avoid starving input when a page is busy.
                        for _ in 0..31 {
                            let Ok(next) = rx.try_recv() else {
                                break;
                            };
                            view.handle(next, window, cx);
                        }
                        view.taskbar.update(window, view.queue.summary());
                        if !view.background {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.can_close(window, cx))
                .unwrap_or(true)
        });
        let app = Self {
            webview,
            _context: context,
            startup_error,
            loading: browser_failure.is_none(),
            browser_failure,
            browser_instance: 1,
            browser_errors: 0,
            recent_fault: None,
            software_mode,
            data,
            dir,
            system_downloads: dirs::download_dir(),
            folder_problem: None,
            pending_download: None,
            preference_error: None,
            path_input,
            address,
            current: HOME.into(),
            editing: false,
            panel: None,
            status,
            warning,
            picking: false,
            picker_owner: picker::Owner::new(window),
            resolving: None,
            counter: 0,
            queue,
            options,
            writer,
            tray,
            taskbar: desktop::Taskbar::default(),
            background: false,
            filter: queue::Filter::All,
            search,
            pattern,
            links,
            history_scroll: UniformListScrollHandle::new(),
            query: String::new(),
            message_timer: None,
            preview_choice: None,
            local_probe: None,
            local_copy: false,
            cover_cache: VecDeque::new(),
            validating: false,
            intent: Intent::Save,
            generation: 0,
            expect: None,
            preview: None,
            player_visible: false,
            thumbnail: None,
            cover_signal: None,
            cover_busy: false,
            chosen: None,
            duplicate: None,
            duplicate_id: None,
            deferred: None,
            feed_target: None,
            batch: None,
            import_review: Ok(navigation::LinkReview::default()),
            import_timer: None,
            import_page: 0,
            resume_jobs: VecDeque::new(),
            update_message: None,
            diag: None,
            checking: false,
            last_version: None,
            last_error: None,
            confirm_clear: false,
            settings_tab: 0,
            last_saved: None,
            closing: false,
            tx,
            _inbox: inbox,
        };
        #[cfg(feature = "ui-fixtures")]
        let app = fixtures::populate(app, window, cx);
        app
    }

    fn reconnect(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.webview.is_some() || self.closing || self.startup_error.is_some() {
            return;
        }
        let destination = parse_address(url).unwrap_or_else(|_| HOME.into());
        self.invalidate();
        self.browser_instance = self.browser_instance.wrapping_add(1);
        self._context = None;
        match browser(
            &self.data,
            &destination,
            self.software_mode,
            self.browser_instance,
            &self.tx,
            window,
            cx,
        ) {
            Ok((view, ctx)) => {
                self.webview = Some(view);
                self._context = Some(ctx);
                self.browser_failure = None;
                self.current = destination;
                self.sync_address(window, cx);
                self.loading = true;
                self.info("正在恢复网页…", cx);
            }
            Err(reason) => {
                self.loading = false;
                self.browser_failure = Some(reason);
                self.warn("网页未能恢复，请检查运行环境", cx);
            }
        }
    }
    fn clear_checkpoints(&mut self) {
        for job in &self.queue.jobs {
            if matches!(job.state, State::Paused(_))
                || matches!(&job.state,State::Failed(p) if p.checkpoint)
            {
                job.discard_part_now(&self.data);
            }
        }
    }
    fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.picker_owner.showing() {
            return false;
        }
        self.remember_window(window);
        if self.queue.active() == 0 && self.batch.is_none() && self.deferred.is_none() {
            if !self.options.resume {
                self.clear_checkpoints();
            }
            self.persist();
            return true;
        }
        if self.closing {
            return false;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "还有未完成的下载",
            Some(if self.options.resume {
                "退出时暂停任务，下次可在下载列表中继续。未识别的导入链接不会保留。"
            } else {
                "退出将取消下载和排队的任务，已保存的文件不受影响。"
            }),
            &[
                PromptButton::cancel("继续下载"),
                PromptButton::new(if self.options.resume {
                    "暂停并退出"
                } else {
                    "取消下载并退出"
                }),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(1) {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.closing = true;
                    this.resume_jobs.clear();
                    this.batch = None;
                    this.deferred = None;
                    this.resolving = None;
                    let ids: Vec<_> = this.queue.jobs.iter().map(|j| j.id).collect();
                    for id in ids {
                        if this.options.resume {
                            this.queue.pause(id);
                        } else if this.queue.job(id).is_some_and(|j| j.state.active()) {
                            this.queue.cancel(id, &this.data);
                        }
                    }
                    if !this.options.resume {
                        this.clear_checkpoints();
                    }
                    this.persist();
                    if this.queue.active() == 0 {
                        cx.quit();
                    }
                    this.info("正在结束传输并退出…", cx);
                });
            }
        })
        .detach();
        false
    }

    fn info(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        // Late WebView load events must not replace folder or completion messages.
        self.status = message.into();
        self.warning = false;
        self.last_saved = None;
        self.message_timer = Some(cx.spawn(async move |this, cx| {
            smol::Timer::after(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                if !this.picking
                    && this.resolving.is_none()
                    && this.folder_problem.is_none()
                    && !this.loading
                {
                    this.status = if this.preview.is_some() {
                        String::new()
                    } else {
                        "在网页中打开作品，或粘贴分享文案".into()
                    };
                    this.warning = false;
                    this.last_saved = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    fn warn(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.info(message, cx);
        self.warning = true;
    }

    fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = &self.webview {
            let _ = view.read(cx).raw().focus_parent();
        }
        self.address.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    fn sync_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = if self.current == HOME || self.current == "https://www.douyin.com/jingxuan" {
            String::new()
        } else {
            self.current.clone()
        };
        self.address
            .update(cx, |input, cx| input.set_value(value, window, cx));
        self.editing = false;
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.address.read(cx).value();
        self.open_text(&text, window, cx);
    }
    fn open_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if navigation::multiple_links(text) {
            self.sync_address(window, cx);
            self.show_import_text(text.to_owned(), window, cx);
            return;
        }
        self.navigate(text, window, cx);
    }

    fn navigate(&mut self, input: &str, window: &mut Window, cx: &mut Context<Self>) {
        if parse_address(input).is_ok() {
            self.stop_import();
        }
        self.go(input, window, cx);
    }
    fn go(&mut self, input: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = match parse_address(input) {
            Ok(url) => url,
            Err(message) => {
                self.warn(message, cx);
                self.focus_address(window, cx);
                return;
            }
        };
        let Some(view) = self.webview.clone() else {
            self.reconnect(&url, window, cx);
            return;
        };
        if view.read(cx).raw().load_url(&url).is_err() {
            self.warn("无法打开链接，请检查网址或网络", cx);
            return;
        }
        self.invalidate();
        self.current = url;
        self.sync_address(window, cx);
        window.blur(cx);
        let _ = view.read(cx).raw().focus();
        self.info("正在打开链接…", cx);
        self.loading = true;
    }

    fn submit_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking || self.closing || self.resolving.is_some() || self.validating {
            return;
        }
        let text = self.path_input.read(cx).value();
        match settings::pasted_path(&text) {
            Ok(path) => {
                self.path_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                window.blur(cx);
                self.use_directory(path, false, true, cx);
            }
            Err(error) => self.warn(error, cx),
        }
    }

    fn dismiss_folder_problem(&mut self, cx: &mut Context<Self>) {
        if self.picking {
            return;
        }
        self.folder_problem = None;
        let cancelled = self.pending_download.take().is_some();
        if cancelled {
            self.stop_import();
        }
        self.info(
            if cancelled {
                "已取消此次下载，未更改目录"
            } else {
                "未更改下载目录"
            },
            cx,
        );
    }

    fn choose_directory(&mut self, cx: &mut Context<Self>) {
        if self.picking || self.closing || self.resolving.is_some() || self.validating {
            return;
        }
        self.picking = true;
        let picker = self.picker_owner.open(
            self.dir.clone(),
            settings::app_downloads(&self.data),
            self.pending_download.is_some(),
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = picker
                .recv()
                .await
                .unwrap_or_else(|_| Err("无法打开目录选择器，请直接粘贴文件夹路径".into()));
            let _ = this.update(cx, |this, cx| {
                this.picking = false;
                this.picker_owner.finished();
                match result {
                    Ok(Some(path)) => this.use_directory(path, false, true, cx),
                    Ok(None) => this.dismiss_folder_problem(cx),
                    Err(reason) => {
                        this.folder_problem = Some(settings::FolderProblem {
                            path: PathBuf::new(),
                            reason: reason.clone(),
                            alternative: Some(settings::app_downloads(&this.data)),
                        });
                        this.panel = Some(Panel::Settings);
                        this.warn(reason, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn use_directory(
        &mut self,
        dir: PathBuf,
        create: bool,
        remember: bool,
        cx: &mut Context<Self>,
    ) {
        if self.picking || self.closing || self.resolving.is_some() || self.validating {
            return;
        }
        let data = self.data.clone();
        let current = self.dir.clone();
        self.picking = true;
        self.info("正在检查保存位置…", cx);
        cx.spawn(async move |this, cx| {
            let result = smol::unblock(move || {
                settings::validate_destination(&dir, create, current.as_deref(), &data)?;
                // A failure in the profile directory must not discard a usable
                // video directory or the user's already-resolved video.
                let error = if remember {
                    Settings {
                        download_dir: Some(dir.clone()),
                    }
                    .save(&data)
                    .err()
                    .map(|e| {
                        format!(
                            "本次可用，但未能记住此位置。设置文件写入失败 · {}",
                            settings::describe_error(&e)
                        )
                    })
                } else {
                    None
                };
                Ok::<_, settings::FolderProblem>((dir, error))
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.picking = false;
                match result {
                    Ok((dir, error)) => {
                        this.dir = Some(dir);
                        this.folder_problem = None;
                        if remember {
                            this.preference_error = error;
                        }
                        if let Some(request) = this.pending_download.take() {
                            this.enqueue_pending(request, cx);
                        } else {
                            this.info("已更新下载目录", cx);
                        }
                        if let Some(reason) = this.preference_error.clone() {
                            this.warn(reason, cx);
                        }
                    }
                    Err(problem) => {
                        this.warn(format!("{}，请重新选择保存位置", problem.reason), cx);
                        this.folder_problem = Some(problem);
                        this.panel = Some(Panel::Settings);
                    }
                }
            });
        })
        .detach();
    }

    fn open_directory(&mut self, cx: &mut Context<Self>) {
        let Some(path) = &self.dir else {
            self.choose_directory(cx);
            return;
        };
        self.file_action(path.clone(), actions::FileAction::Directory, cx);
    }

    fn show_licenses(&mut self, cx: &mut Context<Self>) {
        let contents = concat!(
            include_str!("../THIRD_PARTY_NOTICES.md"),
            "\n\n",
            include_str!("../LICENSE"),
            "\n\n",
            include_str!("../THIRD_PARTY_LICENSES.txt")
        );
        let path = self.data.join("Open-source-licenses.txt");
        cx.spawn(async move |this, cx| {
            let error = smol::unblock(move || {
                std::fs::write(&path, contents).is_err() || open::that_detached(path).is_err()
            })
            .await;
            if error {
                let _ = this.update(cx, |this, cx| {
                    this.warn("无法打开本地许可文件，可在项目主页查看", cx)
                });
            }
        })
        .detach();
    }
}

fn debug_port() -> Option<u16> {
    std::env::var("DOUYIN_DESK_CDP_PORT")
        .ok()?
        .parse()
        .ok()
        .filter(|port| *port > 0)
}

#[cfg(feature = "ui-fixtures")]
fn fixture_mode() -> bool {
    std::env::var_os("DOUYIN_DESK_FIXTURE").is_some()
        && std::env::var_os("DOUYIN_DESK_DATA_DIR").is_some()
        && !fixtures::web_mode()
}
#[cfg(not(feature = "ui-fixtures"))]
fn fixture_mode() -> bool {
    false
}
fn initial_bounds(
    prefs: &Options,
    area: Bounds<Pixels>,
    last: Option<Point<Pixels>>,
) -> WindowBounds {
    let max_width = area.size.width * 0.94;
    let max_height = area.size.height * 0.92;
    let old_size = size(px(1392.).min(max_width), px(900.).min(max_height));
    let old_origin = area.center() - (old_size / 2.).into();
    // Widen the old centered default once. A custom size, a moved window
    // or an explicit resize back to 1392 after the upgrade must survive.
    let migrate = prefs.window_layout == 0
        && !prefs.maximized
        && (prefs.width as f32 - f32::from(old_size.width)).abs() <= 0.5
        && (prefs.height as f32 - f32::from(old_size.height)).abs() <= 0.5
        && last.is_some_and(|p| {
            f32::from(p.x - old_origin.x).abs() <= 1. && f32::from(p.y - old_origin.y).abs() <= 1.
        });
    let dimensions = size(
        px(if !migrate && prefs.width >= 760 {
            prefs.width as f32
        } else {
            1600.
        })
        .min(max_width),
        px(if !migrate && prefs.height >= 500 {
            prefs.height as f32
        } else {
            900.
        })
        .min(max_height),
    );
    let origin = last
        .filter(|_| !migrate)
        .map(|p| {
            point(
                p.x.min(area.origin.x + area.size.width - dimensions.width)
                    .max(area.origin.x),
                p.y.min(area.origin.y + area.size.height - dimensions.height)
                    .max(area.origin.y),
            )
        })
        .unwrap_or_else(|| area.center() - (dimensions / 2.).into());
    let bounds = Bounds::new(origin, dimensions);
    if prefs.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

fn main() {
    if let Some(code) = runtime::diagnostic(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }
    #[cfg(target_os = "windows")]
    {
        // WebView2 is a native child of the GPUI window.
        std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true");
        if let Some(port) = debug_port() {
            std::env::set_var(
                "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                format!("--remote-debugging-port={port}"),
            );
        }
    }
    gpui_kit::application()
        .with_assets(ui::DeskIcons)
        .run(|cx| {
            gpui_kit::init(cx);
            let data = settings::data_dir();
            let lease = data.as_ref().ok().and_then(|p| library::acquire(p).ok());
            let library = data
                .as_ref()
                .ok()
                .map(|p| Library::load(p))
                .unwrap_or_else(|| Ok(Library::default()));
            let prefs = library
                .as_ref()
                .map(|l| l.options.clone())
                .unwrap_or_default();
            ui::theme(prefs.appearance, None, cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let last = prefs
                .position
                .map(|(x, y)| point(px(x as f32), px(y as f32)));
            let screen = last.and_then(|p| {
                cx.displays()
                    .into_iter()
                    .find(|s| s.visible_bounds().contains(&p))
            });
            let restore = screen.is_some();
            let area = screen
                .or_else(|| cx.primary_display())
                .map(|d| d.visible_bounds())
                .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1360.), px(880.))));
            let options = WindowOptions {
                window_bounds: Some(initial_bounds(&prefs, area, last.filter(|_| restore))),
                window_min_size: Some(size(
                    px(760.).min(area.size.width),
                    px(500.).min(area.size.height),
                )),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title(APP_TITLE);
                cx.new(|cx| AppView::new(window, cx, data, library, lease))
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(test)]
fn test_dir() -> tempfile::TempDir {
    // Keep test contents next to the test binary, including on hosts with a restricted %TEMP%.
    let binary = std::env::current_exe().unwrap();
    tempfile::tempdir_in(binary.parent().unwrap()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::{
        clip, initial_bounds, point, px, size, Bounds, ClientMessage, Options, WindowBounds,
    };

    #[test]
    fn wide_default_and_legacy_layout_respect_manual_resizes() {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(2048.), px(1104.)));
        let mut prefs = Options::default();
        let fresh = initial_bounds(&prefs, area, None).get_bounds();
        assert_eq!(fresh.size, size(px(1600.), px(900.)));
        assert_eq!(fresh.origin, point(px(224.), px(102.)));
        prefs.width = 1392;
        prefs.height = 900;
        let centered = Some(point(px(328.), px(102.)));
        assert_eq!(initial_bounds(&prefs, area, centered).get_bounds(), fresh);
        let moved = Some(point(px(23.), px(44.)));
        assert_eq!(
            initial_bounds(&prefs, area, moved).get_bounds().size.width,
            px(1392.)
        );
        prefs.window_layout = 1;
        assert_eq!(
            initial_bounds(&prefs, area, centered)
                .get_bounds()
                .size
                .width,
            px(1392.)
        );
        prefs.width = 1606;
        prefs.maximized = true;
        let restored = initial_bounds(&prefs, area, moved);
        assert!(matches!(restored, WindowBounds::Maximized(_)));
        assert_eq!(restored.get_bounds().size.width, px(1606.));
    }

    #[test]
    fn small_or_secondary_screens_keep_the_window_in_the_work_area() {
        let area = Bounds::new(point(px(-1120.), px(50.)), size(px(1120.), px(660.)));
        let prefs = Options {
            width: 1800,
            height: 1100,
            ..Default::default()
        };
        let bounds = initial_bounds(&prefs, area, Some(point(px(-60.), px(600.)))).get_bounds();
        assert_eq!(bounds.size, size(px(1120.) * 0.94, px(660.) * 0.92));
        assert!(bounds.origin.x >= area.origin.x && bounds.origin.y >= area.origin.y);
        assert!(bounds.origin.x + bounds.size.width <= px(0.));
        assert!(bounds.origin.y + bounds.size.height <= px(710.));
    }

    #[test]
    fn parses_browser_request_and_rejects_bad_ids() {
        let json = r#"{"type":"download","token":3,"aweme_id":"123","title":"clip","author":"me","candidates":[{"urls":["https://v.douyinvod.com/test"]}]}"#;
        let ClientMessage::Download { token, mut request } = serde_json::from_str(json).unwrap()
        else {
            panic!()
        };
        assert_eq!(token, 3);
        assert!(request.clone().validate().is_ok());
        request.aweme_id = "../".into();
        assert!(request.validate().is_err());
        assert!(serde_json::from_str::<ClientMessage>(&json.replace(r#""token":3,"#, "")).is_err());
        assert_eq!(clip("中\n文123", 3), "中 文…");
    }
}

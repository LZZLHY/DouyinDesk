#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod download;
mod file_copy;
mod navigation;
mod picker;
mod queue;
mod runtime;
mod settings;
mod ui;

use gpui_kit::{
    component::input::{InputEvent, InputState},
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

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub urls: Vec<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bitrate: Option<u64>,
    pub size: Option<u64>,
    pub codec: Option<String>,
    pub label: Option<String>,
    pub format: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DownloadRequest {
    pub aweme_id: String,
    pub title: String,
    pub author: String,
    pub candidates: Vec<Candidate>,
}

impl DownloadRequest {
    fn validate(mut self) -> Result<Self, &'static str> {
        if !navigation::valid_id(&self.aweme_id) {
            return Err("作品编号无效，请刷新页面");
        }
        self.candidates.truncate(80);
        self.candidates.retain(|c| (1..=5).contains(&c.urls.len()));
        if self.candidates.is_empty() {
            return Err("该视频没有可用的下载地址");
        }
        self.title = clip(&self.title, 500);
        self.author = clip(&self.author, 100);
        Ok(self)
    }
}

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
    Ipc(String),
    Navigate(String),
    Loaded(String),
    Blocked,
    Progress {
        id: usize,
        detail: String,
        fraction: Option<f32>,
    },
    Finished {
        id: usize,
        result: Result<download::Saved, String>,
    },
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Panel {
    Downloads,
    Settings,
}

struct AppView {
    // The native child must be released before its WebContext.
    webview: Option<Entity<WebView>>,
    _context: Option<wry::WebContext>,
    startup_error: Option<String>,
    data: PathBuf,
    dir: Option<PathBuf>,
    system_downloads: Option<PathBuf>,
    folder_problem: Option<settings::FolderProblem>,
    pending_download: Option<DownloadRequest>,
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
    tx: &Sender<AppEvent>,
    window: &mut Window,
    cx: &mut App,
) -> Result<(Entity<WebView>, wry::WebContext), String> {
    let mut context = wry::WebContext::new(Some(data.join("WebView2")));
    let (ipc, navigate, load, popup, blocked) =
        (tx.clone(), tx.clone(), tx.clone(), tx.clone(), tx.clone());
    let builder = wry::WebViewBuilder::new_with_web_context(&mut context)
        .with_url(HOME)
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
            if matches!(event, wry::PageLoadEvent::Finished) {
                let _ = load.try_send(AppEvent::Loaded(url));
            }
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
    Ok((cx.new(|_| view), context))
}

impl AppView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, rx) = smol::channel::bounded(128);
        let mut startup_error = None;
        let data = settings::data_dir().unwrap_or_else(|error| {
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
            match browser(&data, &tx, window, cx) {
                Ok((view, ctx)) => {
                    webview = Some(view);
                    context = Some(ctx);
                }
                Err(message) => startup_error = Some(message),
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

        let inbox = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this
                    .update_in(cx, |view, window, cx| {
                        view.handle(event, window, cx);
                        cx.notify();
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
        Self {
            webview,
            _context: context,
            startup_error,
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
            loading: true,
            panel: None,
            status,
            warning,
            picking: false,
            picker_owner: picker::Owner::new(window),
            resolving: None,
            counter: 0,
            queue: Queue::default(),
            closing: false,
            tx,
            _inbox: inbox,
        }
    }

    fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.picker_owner.showing() {
            return false;
        }
        if self.queue.active() == 0 {
            return true;
        }
        if self.closing {
            return false;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "还有未完成的下载",
            Some("退出将取消正在下载和排队的任务，已保存的文件不受影响。"),
            &[
                PromptButton::cancel("继续下载"),
                PromptButton::new("取消下载并退出"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(1) {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.closing = true;
                    let ids: Vec<_> = this.queue.jobs.iter().map(|j| j.id).collect();
                    for id in ids {
                        this.queue.cancel(id);
                    }
                    if this.queue.active() == 0 {
                        cx.quit();
                    }
                    this.info("正在取消下载并退出…", cx);
                });
            }
        })
        .detach();
        false
    }

    fn info(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        // Late WebView load events must not replace folder or completion messages.
        self.loading = false;
        self.status = message.into();
        self.warning = false;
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
        self.navigate(&text, window, cx);
    }

    fn navigate(&mut self, input: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = match parse_address(input) {
            Ok(url) => url,
            Err(message) => {
                self.warn(message, cx);
                self.focus_address(window, cx);
                return;
            }
        };
        let Some(view) = self.webview.clone() else {
            return;
        };
        if view.read(cx).raw().load_url(&url).is_err() {
            self.warn("无法打开链接，请检查网址或网络", cx);
            return;
        }
        self.resolving = None;
        self.current = url;
        self.sync_address(window, cx);
        window.blur(cx);
        let _ = view.read(cx).raw().focus();
        self.info("正在打开链接…", cx);
        self.loading = true;
    }

    fn request_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_download.is_some() {
            self.panel = Some(Panel::Settings);
            cx.notify();
            return;
        }
        if self.editing && !self.address.read(cx).value().is_empty() {
            self.submit(window, cx);
            if !self.editing {
                self.info("链接已打开，请确认视频后再点下载", cx);
            }
            return;
        }
        if self.resolving.is_some() || self.picking || self.closing {
            return;
        }
        let Some(view) = &self.webview else { return };
        self.counter += 1;
        let token = self.counter;
        if view
            .read(cx)
            .raw()
            .evaluate_script(&format!("window.__douyinDesk?.downloadCurrent({token});"))
            .is_err()
        {
            self.warn("无法识别视频，请刷新后重试", cx);
            return;
        }
        self.resolving = Some(token);
        self.info("正在识别当前视频…", cx);
        cx.spawn(async move |this, cx| {
            smol::Timer::after(Duration::from_secs(8)).await;
            let _ = this.update(cx, |this, cx| {
                if this.resolving == Some(token) {
                    this.resolving = None;
                    this.warn("页面未响应，请刷新并等待视频开始播放", cx);
                }
            });
        })
        .detach();
    }

    fn handle(&mut self, event: AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            AppEvent::Ipc(body) => {
                let Ok(message) = serde_json::from_str::<ClientMessage>(&body) else {
                    return;
                };
                match message {
                    ClientMessage::Location { href } => self.location(href, window, cx),
                    ClientMessage::Address => self.focus_address(window, cx),
                    ClientMessage::Toast { token, message } if self.resolving == Some(token) => {
                        self.resolving = None;
                        self.warn(clip(&message, 120), cx);
                    }
                    ClientMessage::Download { token, request } if self.resolving == Some(token) => {
                        self.resolving = None;
                        match request.validate() {
                            Ok(request) => self.prepare_download(request, cx),
                            Err(error) => self.warn(error, cx),
                        }
                    }
                    _ => {}
                }
            }
            AppEvent::Navigate(url) => self.navigate(&url, window, cx),
            AppEvent::Loaded(url) => {
                self.location(url, window, cx);
                if self.loading && !self.warning && self.resolving.is_none() {
                    self.info("打开作品后，点击「下载当前视频」", cx);
                }
                self.loading = false;
            }
            AppEvent::Blocked => self.warn("仅支持在应用内打开抖音网页，请用顶部按钮下载视频", cx),
            AppEvent::Progress {
                id,
                detail,
                fraction,
            } => {
                if let Some(job) = self.queue.job_mut(id) {
                    if let State::Running {
                        detail: text,
                        fraction: ratio,
                        ..
                    } = &mut job.state
                    {
                        *text = detail;
                        *ratio = fraction;
                    }
                }
            }
            AppEvent::Finished { id, result } => {
                self.queue.finish(id, result);
                if self.closing {
                    if self.queue.active() == 0 {
                        cx.quit();
                    }
                    return;
                }
                if let Some(job) = self.queue.job_mut(id) {
                    let message = format!("{}  ·  {}", job.state.detail(), clip(job.title(), 38));
                    if matches!(job.state, State::Failed(_)) {
                        self.panel = Some(Panel::Downloads);
                        self.warn(message, cx);
                    } else {
                        self.info(message, cx);
                    }
                }
                self.queue.start_waiting(&self.tx);
            }
        }
    }

    fn location(&mut self, href: String, window: &mut Window, cx: &mut Context<Self>) {
        if href.len() > 16_384 || web_url(&href).is_none() || self.current == href {
            return;
        }
        self.current = href;
        if !self.editing {
            self.sync_address(window, cx);
        }
    }

    fn prepare_download(&mut self, request: DownloadRequest, cx: &mut Context<Self>) {
        if self.picking || self.closing || self.pending_download.is_some() {
            return;
        }
        self.pending_download = Some(request);
        if let Some(dir) = self.dir.clone() {
            self.use_directory(dir, false, false, cx);
        } else {
            self.choose_directory(cx);
        }
    }

    fn submit_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking || self.closing || self.resolving.is_some() {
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
        if self.picking || self.closing || self.resolving.is_some() {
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
        if self.picking || self.closing || self.resolving.is_some() {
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
                            this.enqueue(request, cx);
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

    fn enqueue(&mut self, request: DownloadRequest, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        let Some(dir) = self.dir.clone() else { return };
        match self.queue.add(request, dir) {
            Ok(()) => {
                self.queue.start_waiting(&self.tx);
                self.info("已加入下载列表", cx);
            }
            Err(message) => self.warn(message, cx),
        }
    }

    fn open_directory(&mut self, cx: &mut Context<Self>) {
        let Some(path) = &self.dir else {
            self.choose_directory(cx);
            return;
        };
        if !path.is_dir() || open::that_detached(path).is_err() {
            self.warn("无法打开文件夹，请检查下载目录是否仍然可用", cx);
        }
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
        if std::fs::write(&path, contents).is_err() || open::that_detached(path).is_err() {
            self.warn("无法打开本地许可文件，可在项目主页查看", cx);
        }
    }
}

fn debug_port() -> Option<u16> {
    std::env::var("DOUYIN_DESK_CDP_PORT")
        .ok()?
        .parse()
        .ok()
        .filter(|port| *port > 0)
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
            ui::theme(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let area = cx
                .primary_display()
                .map(|d| d.visible_bounds())
                .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1360.), px(880.))));
            let dimensions = size(
                px(1392.).min(area.size.width * 0.94),
                px(900.).min(area.size.height * 0.92),
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    area.center() - (dimensions / 2.).into(),
                    dimensions,
                ))),
                window_min_size: Some(size(px(760.), px(500.))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title(APP_TITLE);
                cx.new(|cx| AppView::new(window, cx))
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
    use super::{clip, ClientMessage};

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

use super::{clip, AppView, Panel, State, HOME};
use crate::queue::Job;
use gpui_kit::{
    assets::IconName as Glyph,
    base::StyledExt,
    component::{
        button::{Button, ButtonVariants},
        input::Input,
        progress::Progress,
        Disableable, Icon, Selectable, Sizable, Theme, ThemeMode,
    },
    prelude::FluentBuilder,
    *,
};

const SHELL: u32 = 0x191b25;
const PANEL: u32 = 0x1d202b;
const LINE: u32 = 0x323644;
const FIELD: u32 = 0x12141d;
const INK: u32 = 0xf1f3f9;
const SUB: u32 = 0xb4bbcd;
const MUTED: u32 = 0x949db2;
const ACTION: u32 = 0x56e6d1;
const ALERT: u32 = 0xffb484;

// Limit the single-file build to the toolbar, input and queue icons.
gpui_kit::assets::icon_assets!(pub DeskIcons, [
    ArrowDownToLine, ArrowLeft, ArrowRight, Check, CircleAlert, CircleCheck, CircleStop, CircleX,
    Clipboard, ClipboardPaste, Clock, Close, Copy, Download, ExternalLink, FileText, FolderCog,
    FolderOpen, FolderSearch, House, Info, Link2, ListVideo, Loader, LockKeyhole, MonitorDown,
    Redo, RotateCcw, RotateCw, Scissors, Settings, ShieldCheck, Undo, X,
]);

pub fn theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |t| {
        t.font_family = "Microsoft YaHei UI".into();
        t.radius = px(8.);
        t.shadow = false;
        t.background = rgb(FIELD).into();
        t.foreground = rgb(INK).into();
        t.muted_foreground = rgb(MUTED).into();
        t.input = rgb(LINE).into();
        t.border = rgb(LINE).into();
        t.accent = rgb(0x323745).into();
        t.accent_foreground = rgb(INK).into();
        t.primary = rgb(ACTION).into();
        t.primary_hover = rgb(0x75f2df).into();
        t.primary_active = rgb(0x38c9b8).into();
        t.primary_foreground = rgb(0x092c2a).into();
        t.button_primary = t.primary;
        t.button_primary_hover = t.primary_hover;
        t.button_primary_active = t.primary_active;
        t.button_primary_foreground = t.primary_foreground;
        t.ring = rgb(ACTION).into();
    });
}

fn icon(name: Glyph, color: u32, size: f32) -> Icon {
    Icon::new(name).size(px(size)).text_color(rgb(color))
}

fn tool(id: &'static str, name: Glyph, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .icon(name)
        .rounded(px(8.))
        .large()
        .accessibility_id(id)
        .accessibility_label(label)
        .tooltip(label)
}

fn section(name: Glyph, label: &'static str) -> Div {
    div()
        .h_flex()
        .items_center()
        .gap_2()
        .text_color(rgb(INK))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(icon(name, ACTION, 17.))
        .child(label)
}

fn rule() -> Div {
    div().h(px(1.)).w_full().flex_shrink_0().bg(rgb(LINE))
}

impl AppView {
    fn toggle(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.panel = (self.panel != Some(panel)).then_some(panel);
        cx.notify();
    }

    fn toolbar(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let active = self.queue.active();
        let queue_label = if active == 0 {
            "下载列表".to_owned()
        } else {
            format!("下载中 {active}")
        };
        let draft = self.editing && !self.address.read(cx).value().is_empty();
        div()
            .h_flex()
            .w_full()
            .h(px(64.))
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_4()
            .bg(rgb(SHELL))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_0p5()
                    .flex_shrink_0()
                    .child(
                        tool("nav-back", Glyph::ArrowLeft, "后退").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.sync_address(window, cx);
                                if let Some(view) = &this.webview {
                                    let _ = view.read(cx).raw().go_back();
                                }
                            },
                        )),
                    )
                    .child(
                        tool("nav-forward", Glyph::ArrowRight, "前进").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.sync_address(window, cx);
                                if let Some(view) = &this.webview {
                                    let _ = view.read(cx).raw().go_forward();
                                }
                            },
                        )),
                    )
                    .child(
                        tool("nav-reload", Glyph::RotateCw, "刷新").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.sync_address(window, cx);
                                if let Some(view) = &this.webview {
                                    let _ = view.read(cx).raw().reload();
                                }
                                this.info("正在刷新…", cx);
                                this.loading = true;
                            },
                        )),
                    )
                    .child(
                        tool("nav-home", Glyph::House, "抖音首页").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.navigate(HOME, window, cx);
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let Some(view) = &this.webview {
                                let _ = view.read(cx).raw().focus_parent();
                            }
                        }),
                    )
                    .child(
                        Input::new(&self.address)
                            .aria_label("抖音网址或分享文案")
                            .accessibility_id("address")
                            .large()
                            .cleanable(true)
                            .prefix(icon(Glyph::Link2, MUTED, 17.))
                            .suffix(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        tool("paste", Glyph::ClipboardPaste, "粘贴并打开")
                                            .small()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let text = cx
                                                    .read_from_clipboard()
                                                    .and_then(|item| item.text())
                                                    .unwrap_or_default();
                                                this.navigate(&text, window, cx);
                                            })),
                                    )
                                    .child(
                                        tool("go", Glyph::ArrowRight, "打开网址").small().on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.submit(window, cx)
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            )
            .child(
                Button::new("download-current")
                    .accessibility_id("download-current")
                    .primary()
                    .large()
                    .rounded(px(9.))
                    .icon(if self.pending_download.is_some() {
                        Glyph::FolderOpen
                    } else if draft {
                        Glyph::ArrowRight
                    } else {
                        Glyph::Download
                    })
                    .label(if self.pending_download.is_some() {
                        "选择保存位置"
                    } else if self.resolving.is_some() {
                        "识别中…"
                    } else if draft {
                        "打开链接"
                    } else {
                        "下载当前视频"
                    })
                    .loading(self.resolving.is_some())
                    .disabled(self.picking || self.closing)
                    .on_click(cx.listener(|this, _, window, cx| this.request_download(window, cx))),
            )
            .child(
                tool("downloads", Glyph::ListVideo, "下载列表")
                    .when(!compact, |b| b.label(queue_label))
                    .selected(self.panel == Some(Panel::Downloads))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(Panel::Downloads, cx))),
            )
            .child(
                tool("settings", Glyph::Settings, "设置与账号")
                    .selected(self.panel == Some(Panel::Settings))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(Panel::Settings, cx))),
            )
    }

    fn change_dir(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        let label = if self.folder_problem.is_some() {
            "重新选择"
        } else if self.dir.is_some() {
            "更改目录"
        } else {
            "选择下载目录"
        };
        Button::new(id)
            .accessibility_id(id)
            .ghost()
            .label(label)
            .icon(Glyph::FolderCog)
            .disabled(self.picking || self.resolving.is_some() || self.closing)
            .on_click(cx.listener(|this, _, _, cx| this.choose_directory(cx)))
    }

    fn footer(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let running = self.queue.jobs.iter().find(|j| j.state.active());
        let show_task =
            running.is_some() && !self.warning && self.resolving.is_none() && !self.picking;
        let (glyph, color, message) = if self.warning {
            (Glyph::CircleAlert, ALERT, self.status.clone())
        } else if let Some(job) = running.filter(|_| show_task) {
            (
                Glyph::ArrowDownToLine,
                ACTION,
                format!("{}  ·  {}", clip(job.title(), 16), job.state.detail()),
            )
        } else if self.status.starts_with("已保存") {
            (Glyph::CircleCheck, ACTION, self.status.clone())
        } else {
            (Glyph::Info, SUB, self.status.clone())
        };
        let folder = self.dir.as_ref().map(|path| path.display().to_string());
        div()
            .h_flex()
            .flex_shrink_0()
            .w_full()
            .h(px(46.))
            .px_4()
            .gap_2()
            .items_center()
            .bg(rgb(SHELL))
            .border_t_1()
            .border_color(rgb(LINE))
            .text_size(px(13.))
            .child(icon(glyph, color, 16.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(color))
                    .child(message),
            )
            .child(div().h(px(18.)).w(px(1.)).bg(rgb(LINE)))
            .when_some(folder, |row, folder| {
                let caption = self
                    .dir
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| folder.clone());
                row.child(
                    Button::new("open-downloads")
                        .accessibility_id("open-downloads")
                        .ghost()
                        .icon(Glyph::FolderOpen)
                        .label(if compact {
                            "打开目录".to_owned()
                        } else {
                            clip(&caption, 23)
                        })
                        .accessibility_label("打开下载目录")
                        .tooltip(folder)
                        .on_click(cx.listener(|this, _, _, cx| this.open_directory(cx))),
                )
            })
            .when(
                self.dir.is_none() && !compact && self.folder_problem.is_none(),
                |row| row.child(div().text_color(rgb(MUTED)).child("首次下载时选择保存位置")),
            )
            .child(self.change_dir("choose-directory", cx))
    }

    fn path_editor(&self, cx: &mut Context<Self>) -> Div {
        let disabled = self.picking || self.closing || self.resolving.is_some();
        div()
            .h_flex()
            .items_center()
            .w_full()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let Some(view) = &this.webview {
                                let _ = view.read(cx).raw().focus_parent();
                            }
                        }),
                    )
                    .child(
                        Input::new(&self.path_input)
                            .accessibility_id("path-input")
                            .aria_label("下载文件夹路径")
                            .cleanable(true),
                    ),
            )
            .child(
                Button::new("apply-path")
                    .accessibility_id("apply-path")
                    .label("应用")
                    .disabled(disabled)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_path(window, cx))),
            )
    }

    fn folder_section(&self, cx: &mut Context<Self>) -> Div {
        let disabled = self.picking || self.resolving.is_some() || self.closing;
        let path_label = |path: &std::path::Path| {
            div()
                .text_size(px(13.))
                .line_height(px(21.))
                .text_color(rgb(INK))
                .child(path.display().to_string().replace('\\', "\\\u{200b}"))
        };
        let mut section_body = div().v_flex().gap_3().flex_shrink_0();
        if let Some(problem) = &self.folder_problem {
            let pending = self.pending_download.is_some();
            section_body = section_body
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .child(icon(Glyph::CircleAlert, ALERT, 18.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(15.))
                                .text_color(rgb(ALERT))
                                .child("无法使用这个位置"),
                        ),
                )
                .child(path_label(&problem.path))
                .child(div().text_color(rgb(ALERT)).child(problem.reason.clone()))
                .when_some(self.pending_download.as_ref(), |body, request| {
                    body.child(div().text_color(rgb(SUB)).child(format!(
                        "待下载 · {}",
                        if request.title.is_empty() {
                            "抖音视频".to_string()
                        } else {
                            clip(&request.title, 32)
                        }
                    )))
                });
            if let Some(alt) = &problem.alternative {
                let current = self.dir.as_deref() == Some(alt.as_path());
                let location = alt.clone();
                section_body = section_body
                    .child(rule())
                    .child(section(
                        Glyph::FolderOpen,
                        if current {
                            "已设置的保存位置"
                        } else {
                            "建议保存到"
                        },
                    ))
                    .child(path_label(alt))
                    .child(
                        Button::new("use-alternative")
                            .accessibility_id("use-alternative")
                            .primary()
                            .large()
                            .icon(Glyph::Check)
                            .disabled(disabled)
                            .label(if pending {
                                "使用此位置并继续下载"
                            } else {
                                "使用此位置"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.use_directory(location.clone(), !current, true, cx);
                            })),
                    );
            }
            return section_body
                .child(self.path_editor(cx))
                .child(
                    div()
                        .h_flex()
                        .gap_1()
                        .items_center()
                        .child(self.change_dir("settings-directory", cx))
                        .child(
                            Button::new("cancel-location")
                                .accessibility_id("cancel-location")
                                .ghost()
                                .disabled(self.picking)
                                .label(if pending { "取消下载" } else { "取消" })
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.dismiss_folder_problem(cx)),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .text_size(px(12.))
                        .line_height(px(20.))
                        .child(
                            "确认前不会更改原目录。可重新选择其他文件夹，或在系统允许写入后重试。",
                        ),
                );
        }

        let local = crate::settings::app_downloads(&self.data);
        section_body
            .child(section(Glyph::FolderOpen, "下载位置"))
            .when(crate::runtime::low(), |body| {
                body.child(
                    div()
                        .text_color(rgb(ALERT))
                        .child(crate::runtime::LOW_MESSAGE),
                )
            })
            .when_some(self.dir.as_ref(), |body, dir| body.child(path_label(dir)))
            .when(self.dir.is_none(), |body| {
                body.child("首次下载时会询问保存位置，也可以现在选择。")
            })
            .when_some(self.preference_error.clone(), |body, reason| {
                body.child(div().text_color(rgb(ALERT)).child(reason))
            })
            .child(self.path_editor(cx))
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(self.change_dir("settings-directory", cx))
                    .when(self.dir.is_some(), |row| {
                        row.child(
                            Button::new("show-dir")
                                .ghost()
                                .icon(Glyph::FolderOpen)
                                .label("打开")
                                .on_click(cx.listener(|this, _, _, cx| this.open_directory(cx))),
                        )
                    }),
            )
            .when_some(
                self.system_downloads
                    .clone()
                    .filter(|dir| self.dir.as_ref() != Some(dir)),
                |body, dir| {
                    body.child(
                        Button::new("use-system-downloads")
                            .accessibility_id("use-system-downloads")
                            .label("使用系统下载目录")
                            .icon(Glyph::Download)
                            .disabled(disabled)
                            .tooltip(dir.display().to_string())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.use_directory(dir.clone(), false, true, cx);
                            })),
                    )
                },
            )
            .when(self.dir.as_ref() != Some(&local), |body| {
                body.child(
                    Button::new("use-app-directory")
                        .accessibility_id("use-app-directory")
                        .label("使用应用下载目录")
                        .icon(Glyph::FolderOpen)
                        .disabled(disabled)
                        .tooltip(local.display().to_string())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.use_directory(local.clone(), true, true, cx);
                        })),
                )
            })
            .when(crate::settings::download_override().is_some(), |body| {
                body.child("下次启动时，环境变量指定的目录优先。")
            })
    }

    fn settings_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().v_flex().id(if self.folder_problem.is_some() { "location-recovery" } else { "preferences" })
            .flex_1().min_h_0().overflow_y_scroll()
            .p_5().gap_4().text_size(px(13.)).line_height(px(22.)).text_color(rgb(SUB))
            .child(self.folder_section(cx))
            .child(rule())
            .child(section(Glyph::ShieldCheck, "抖音账号"))
            .child("在网页右上角登录、切换或退出账号。登录状态保存在本机，过期后需要重新登录。")
            .child(div().h_flex().gap_2().items_center().text_color(rgb(MUTED))
                .child(icon(Glyph::LockKeyhole, MUTED, 15.)).child("由 WebView2 管理，不导出 Cookie"))
            .child(rule())
            .child(section(Glyph::Info, concat!("DouyinDesk   ", env!("CARGO_PKG_VERSION"))))
            .child("参考 JoeanAmier 的 DouK-Downloader 5.8，使用 Rust 独立实现。仅保存自己拥有或获得授权的作品。")
            .child("© 2026 DouyinDesk 贡献者。依 GPLv3 可修改和再分发，本软件不提供担保。")
            .child(div().h_flex().gap_1()
                .child(Button::new("license").ghost().icon(Glyph::FileText).label("开源许可")
                    .on_click(cx.listener(|this, _, _, cx| this.show_licenses(cx))))
                .child(Button::new("project").ghost().icon(Glyph::ExternalLink).label("项目源码")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if open::that_detached(env!("CARGO_PKG_REPOSITORY")).is_err() {
                            this.warn("无法打开默认浏览器", cx);
                        }
                    }))))
    }

    fn job_row(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let id = job.id;
        let (glyph, color) = match job.state {
            State::Waiting => (Glyph::Clock, SUB),
            State::Running { .. } => (Glyph::ArrowDownToLine, ACTION),
            State::Saved(_) => (Glyph::CircleCheck, ACTION),
            State::Failed(_) => (Glyph::CircleAlert, ALERT),
            State::Cancelled => (Glyph::CircleX, MUTED),
        };
        let mut row = div()
            .v_flex()
            .w_full()
            .gap_2()
            .p_4()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon(glyph, color, 16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(14.))
                            .child(job.title().to_owned()),
                    ),
            )
            .when(!job.request.author.is_empty(), |row| {
                row.child(
                    div()
                        .truncate()
                        .text_color(rgb(MUTED))
                        .text_size(px(12.))
                        .child(format!("@{}", job.request.author)),
                )
            });
        if let State::Running { fraction, .. } = &job.state {
            row = row.child(
                Progress::new(("progress", id))
                    .small()
                    .color(rgb(ACTION))
                    .loading(fraction.is_none())
                    .value(fraction.unwrap_or(0.) * 100.),
            );
        }
        let action = match &job.state {
            State::Saved(file) => {
                let path = file.path.clone();
                Button::new(("reveal", id))
                    .icon(Glyph::FolderSearch)
                    .label("定位文件")
                    .tooltip(path.display().to_string())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if path.is_file() {
                            cx.reveal_path(&path);
                        } else {
                            this.warn("文件可能已被移动或删除", cx);
                        }
                    }))
            }
            State::Waiting | State::Running { .. } => Button::new(("cancel", id))
                .icon(Glyph::CircleStop)
                .label("取消")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.queue.cancel(id);
                    this.info("已请求取消下载", cx);
                })),
            State::Failed(_) | State::Cancelled => Button::new(("retry", id))
                .icon(Glyph::RotateCcw)
                .label("重试")
                .disabled(
                    self.picking
                        || self.pending_download.is_some()
                        || self.resolving.is_some()
                        || self.closing,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(request) = this.queue.job_mut(id).map(|job| job.request.clone()) {
                        this.prepare_download(request, cx);
                    }
                })),
        };
        row.child(
            div()
                .text_size(px(12.))
                .text_color(rgb(color))
                .child(job.state.detail()),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(MUTED))
                        .text_size(px(12.))
                        .child(job.dir.display().to_string()),
                )
                .when_some(
                    match &job.state {
                        State::Saved(file) => Some(file.path.clone()),
                        _ => None,
                    },
                    |row, path| {
                        row.child(
                            Button::new(("copy-file", id))
                                .ghost()
                                .small()
                                .accessibility_id(format!("copy-file-{id}"))
                                .icon(Glyph::Copy)
                                .label("复制文件")
                                .tooltip("复制视频文件，可在资源管理器中粘贴")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !path.is_file() {
                                        this.warn("文件可能已被移动或删除", cx);
                                    } else if crate::file_copy::copy(&path).is_ok() {
                                        this.info(
                                            "已复制视频文件，打开目标文件夹后按 Ctrl + V 粘贴",
                                            cx,
                                        );
                                    } else {
                                        this.warn(
                                            "剪贴板暂不可用，请用「定位文件」在资源管理器中复制",
                                            cx,
                                        );
                                    }
                                })),
                        )
                    },
                )
                .child(action.ghost().small()),
        )
    }

    fn downloads_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.queue.jobs.is_empty();
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .when(empty, |p| {
                p.child(
                    div()
                        .v_flex()
                        .items_center()
                        .gap_3()
                        .pt(px(72.))
                        .px_5()
                        .child(icon(Glyph::MonitorDown, MUTED, 40.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(16.))
                                .child("还没有下载任务"),
                        )
                        .child(
                            div()
                                .text_center()
                                .text_color(rgb(SUB))
                                .text_size(px(13.))
                                .line_height(px(22.))
                                .child(
                                    "播放作品后点击「下载当前视频」，这里会显示进度和保存结果。",
                                ),
                        ),
                )
            })
            .when(!empty, |p| {
                p.child(
                    div()
                        .id("queue")
                        .v_flex()
                        .min_h_0()
                        .flex_1()
                        .overflow_y_scroll()
                        .children(
                            self.queue
                                .jobs
                                .iter()
                                .rev()
                                .map(|job| self.job_row(job, cx)),
                        ),
                )
                .child(rule())
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .px_4()
                        .py_2()
                        .child(
                            div()
                                .text_color(rgb(MUTED))
                                .text_size(px(12.))
                                .child("仅显示本次运行的任务"),
                        )
                        .child(
                            Button::new("clear")
                                .ghost()
                                .small()
                                .label("清除记录")
                                .tooltip("保留文件和未完成的任务")
                                .disabled(self.queue.jobs.len() == self.queue.active())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.queue.jobs.retain(|j| j.state.active());
                                    this.info("已清除记录，保存的文件仍在原目录", cx);
                                })),
                        ),
                )
            })
    }

    fn side_panel(&self, panel: Panel, narrow: bool, cx: &mut Context<Self>) -> Div {
        let title = match panel {
            Panel::Settings => "设置与账号",
            Panel::Downloads => "下载列表",
        };
        div()
            .v_flex()
            .flex_shrink_0()
            .w(px(if narrow { 320. } else { 360. }))
            .h_full()
            .bg(rgb(PANEL))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .h_flex()
                    .h(px(56.))
                    .items_center()
                    .justify_between()
                    .pl_5()
                    .pr_3()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        tool("close-panel", Glyph::X, "关闭面板").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.panel = None;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(rule())
            .when(panel == Panel::Settings, |side| {
                side.child(self.settings_panel(cx))
            })
            .when(panel == Panel::Downloads, |side| {
                side.child(self.downloads_panel(cx))
            })
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(1060.);
        let root = div()
            .v_flex()
            .size_full()
            .bg(rgb(SHELL))
            .text_color(rgb(INK))
            .font_family("Microsoft YaHei UI");
        if let Some(error) = &self.startup_error {
            return root
                .justify_center()
                .items_center()
                .gap_4()
                .child(icon(Glyph::CircleAlert, ALERT, 36.))
                .child("无法启动 DouyinDesk")
                .child(div().w(px(480.)).text_color(rgb(SUB)).child(error.clone()));
        }
        root.capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            if key.modifiers.control && key.key == "l" {
                cx.stop_propagation();
                this.focus_address(window, cx);
            } else if key.key == "escape" {
                if this.path_input.focus_handle(cx).is_focused(window) {
                    this.path_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                    window.blur(cx);
                } else if this.editing || this.address.focus_handle(cx).is_focused(window) {
                    this.sync_address(window, cx);
                    window.blur(cx);
                    if let Some(view) = &this.webview {
                        let _ = view.read(cx).raw().focus();
                    }
                } else {
                    this.panel = None;
                }
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .child(self.toolbar(compact, cx))
        .child(
            div()
                .h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .children(self.webview.clone()),
                )
                .when_some(self.panel, |row, panel| {
                    row.child(self.side_panel(panel, compact, cx))
                }),
        )
        .child(self.footer(compact, cx))
    }
}

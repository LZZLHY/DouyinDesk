//! Native player chrome. The WebView2 child always owns its full rectangle.
//! Draw panels beside it so neither menus nor recovery actions can be occluded.
use super::{
    clip, library, naming, quality, AppView, Export, Intent, Mode, Panel, Shortcut, State, HOME,
};
use crate::{
    library::Appearance,
    queue::{Filter, Job},
};
use gpui_kit::{
    assets::IconName as Glyph,
    base::StyledExt,
    component::{
        button::{Button, ButtonGroup, ButtonVariants},
        input::{Input, Textarea},
        progress::Progress,
        switch::Switch,
        Disableable, Icon, Selectable, Sizable, Theme, ThemeMode,
    },
    prelude::FluentBuilder,
    *,
};
mod choice;
mod jobs;
mod preferences;

const SHELL: u32 = 0x17191f;
const PANEL: u32 = 0x1b1e26;
const LINE: u32 = 0x30343f;
const FIELD: u32 = 0x101218;
const LIFT: u32 = 0x252a34;
const INK: u32 = 0xf3f5fa;
const SUB: u32 = 0xc3cad6;
const MUTED: u32 = 0x9da8bb;
const ACTION: u32 = 0x59e1d0;
const ALERT: u32 = 0xffb174;
const ERROR: u32 = 0xff8b97;
const TINT: u32 = 0x183832;
thread_local! {static LIGHT:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
fn tone(color: u32) -> Rgba {
    rgb(if LIGHT.get() {
        match color {
            SHELL => 0xf8f9fb,
            PANEL => 0xffffff,
            LINE => 0xdfe4ea,
            FIELD => 0xedf0f5,
            LIFT => 0xf2f5f9,
            INK => 0x161d29,
            SUB => 0x3b4656,
            MUTED => 0x596779,
            ACTION => 0x006d64,
            ALERT => 0x925115,
            ERROR => 0xb13041,
            TINT => 0xe0f5f1,
            _ => color,
        }
    } else {
        color
    })
}

gpui_kit::assets::icon_assets!(pub DeskIcons,[
    ArrowDownToLine,ArrowUpToLine,ArrowLeft,ArrowRight,Check,CircleAlert,CircleCheck,CircleStop,CircleX,
    Clipboard,ClipboardPaste,Clock,Close,Copy,Download,ExternalLink,FileText,FolderCog,FolderOpen,
    FolderSearch,House,Info,Link2,ListVideo,Loader,LockKeyhole,MonitorDown,MonitorPlay,Redo,RotateCcw,RotateCw,
    Scissors,Settings,ShieldCheck,Undo,X,ChevronDown,ChevronRight,ChevronLeft,Pause,Play,Images,
    ListPlus,Search,Sun,Moon,Monitor,SlidersHorizontal,HardDrive,Keyboard,RefreshCw,Activity,
    FolderInput,FileInput,Image,CloudDownload,FileDown,Video,Film,Camera,Gauge,Bell,Palette,
    CirclePause,ArrowUpRight,SquareArrowOutUpRight,FolderClock,CheckCheck,LayoutList,ClipboardList,
    File,Trash,ScanLine,Eye,EyeOff,Minus,Plus,Settings2,
]);

pub fn theme(appearance: Appearance, window: Option<&mut Window>, cx: &mut App) {
    let mode = match appearance {
        Appearance::Dark => ThemeMode::Dark,
        Appearance::Light => ThemeMode::Light,
        Appearance::System => window
            .as_ref()
            .map(|w| w.appearance())
            .unwrap_or_else(|| cx.window_appearance())
            .into(),
    };
    LIGHT.set(mode == ThemeMode::Light);
    if let Some(w) = window.as_ref() {
        caption(w);
    }
    Theme::change(mode, window, cx);
    Theme::update(cx, |t| {
        t.font_family = "Microsoft YaHei UI".into();
        t.radius = px(8.);
        t.shadow = false;
        t.background = tone(FIELD).into();
        t.foreground = tone(INK).into();
        t.muted_foreground = tone(MUTED).into();
        t.input = tone(LINE).into();
        t.border = tone(LINE).into();
        t.accent = tone(LIFT).into();
        t.accent_foreground = tone(INK).into();
        t.primary = tone(ACTION).into();
        t.primary_hover = rgb(if LIGHT.get() { 0x008478 } else { 0x7ceede }).into();
        t.primary_active = rgb(if LIGHT.get() { 0x005c55 } else { 0x41caba }).into();
        t.primary_foreground = rgb(if LIGHT.get() { 0xffffff } else { 0x072824 }).into();
        t.secondary_active = tone(TINT).into();
        t.button_active = tone(TINT).into();
        t.button_primary = t.primary;
        t.button_primary_hover = t.primary_hover;
        t.button_primary_active = t.primary_active;
        t.button_primary_foreground = t.primary_foreground;
        t.ring = tone(ACTION).into();
    });
}

pub(super) fn caption(window: &Window) {
    crate::desktop::caption(window, LIGHT.get());
}
fn icon(name: Glyph, color: u32, size: f32) -> Icon {
    Icon::new(name).size(px(size)).text_color(tone(color))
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
        .text_color(tone(INK))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(icon(name, ACTION, 17.))
        .child(label)
}

fn rule() -> Div {
    div().h(px(1.)).w_full().flex_shrink_0().bg(tone(LINE))
}

fn meta(text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div()
        .text_size(px(12.))
        .line_height(px(19.))
        .text_color(tone(MUTED))
        .child(text)
}
fn label(text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div()
        .text_color(tone(INK))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}
fn stack() -> Div {
    div().v_flex().w_full().min_w_0().gap_2().flex_shrink_0()
}
fn row() -> Div {
    div()
        .h_flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .flex_shrink_0()
}
fn scroll(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .v_flex()
        .min_h_0()
        .flex_1()
        .overflow_y_scroll()
        .px_5()
        .py_4()
        .gap_4()
        .text_color(tone(SUB))
        .text_size(px(13.))
        .line_height(px(21.))
}
// A stationary bar also covers indeterminate transfers. The adjacent text
// communicates the phase; a stalled socket must not drive a 60 Hz animation.
fn track(fraction: Option<f32>, color: u32) -> Div {
    div()
        .w_full()
        .h(px(4.))
        .flex_shrink_0()
        .rounded(px(2.))
        .bg(tone(LINE))
        .overflow_hidden()
        .when_some(fraction, |d, f| {
            d.child(
                div()
                    .h_full()
                    .w(relative(f.clamp(0., 1.)))
                    .rounded(px(2.))
                    .bg(tone(color)),
            )
        })
}
fn art(pic: Option<&std::sync::Arc<Image>>, gallery: bool, width: f32, height: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(width))
        .h(px(height))
        .rounded(px(6.))
        .overflow_hidden()
        .flex_shrink_0()
        .bg(tone(LIFT))
        .when_some(pic, |d, p| {
            d.child(img(p.clone()).size_full().object_fit(ObjectFit::Cover))
        })
        .when(pic.is_none(), |d| {
            d.child(icon(
                if gallery { Glyph::Images } else { Glyph::Film },
                MUTED,
                18.,
            ))
        })
}

impl AppView {
    pub(crate) fn toggle(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.confirm_clear = false;
        if panel != Panel::Quality && self.panel == Some(Panel::Quality) {
            self.chosen = None;
            self.duplicate = None;
            self.duplicate_id = None;
        }
        if self.panel == Some(panel) {
            self.close_panel(cx);
            return;
        }
        self.panel = Some(panel);
        cx.notify();
    }
    fn close_panel(&mut self, cx: &mut Context<Self>) {
        if self.panel == Some(Panel::Quality) {
            self.chosen = None;
            self.duplicate = None;
            self.duplicate_id = None;
        }
        self.panel = None;
        self.confirm_clear = false;
        cx.notify();
    }
    fn toolbar(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let active = self.queue.active();
        let failed = self.queue.failures();
        let draft = self.editing && !self.address.read(cx).value().trim().is_empty();
        let photos = self.preview.as_ref().is_some_and(|p| p.image_count > 0);
        let pending = self.pending_download.is_some();
        let name = if pending {
            "选择位置"
        } else if self.browser_failure.is_some() && !draft {
            "恢复网页"
        } else if self.duplicate.is_some() {
            "查看记录"
        } else if self.batch.is_some() && !draft {
            "查看导入"
        } else if self.validating {
            "核对中"
        } else if self.resolving.is_some() {
            "识别中"
        } else if draft {
            "打开链接"
        } else if photos {
            "保存图集"
        } else if compact {
            "下载"
        } else {
            "下载当前视频"
        };
        let locked = self.picking
            || self.validating
            || self.closing
            || (self.deferred.is_some() && self.batch.is_none())
            || (self.loading && !draft && !pending && self.batch.is_none());
        let count = if active > 0 {
            format!("下载中 {active}")
        } else if failed > 0 {
            format!("失败 {failed}")
        } else if self.queue.pending() > 0 {
            format!("已暂停 {}", self.queue.pending())
        } else {
            "下载列表".into()
        };
        row()
            .w_full()
            .h(px(60.))
            .px_3()
            .bg(tone(SHELL))
            .border_b_1()
            .border_color(tone(LINE))
            .child(
                row()
                    .gap_0p5()
                    .child(
                        tool("nav-back", Glyph::ArrowLeft, "后退  Alt + ←").on_click(
                            cx.listener(|this, _, w, cx| this.shortcut(Shortcut::Back, w, cx)),
                        ),
                    )
                    .child(
                        tool("nav-forward", Glyph::ArrowRight, "前进  Alt + →").on_click(
                            cx.listener(|this, _, w, cx| this.shortcut(Shortcut::Forward, w, cx)),
                        ),
                    )
                    .child(
                        tool("nav-reload", Glyph::RotateCw, "刷新  Ctrl + R").on_click(
                            cx.listener(|this, _, w, cx| this.shortcut(Shortcut::Refresh, w, cx)),
                        ),
                    )
                    .child(
                        tool("nav-home", Glyph::House, "抖音首页")
                            .on_click(cx.listener(|this, _, w, cx| this.navigate(HOME, w, cx))),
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
                            .cleanable(true)
                            .prefix(icon(Glyph::Link2, MUTED, 16.))
                            .suffix(
                                row()
                                    .gap_0p5()
                                    .child(
                                        tool("paste", Glyph::ClipboardPaste, "粘贴并打开")
                                            .small()
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.paste_link(w, cx);
                                            })),
                                    )
                                    .child(
                                        tool("go", Glyph::ArrowRight, "打开网址  Enter")
                                            .small()
                                            .on_click(
                                                cx.listener(|this, _, w, cx| this.submit(w, cx)),
                                            ),
                                    ),
                            ),
                    ),
            )
            .child(
                ButtonGroup::new("save-actions")
                    .large()
                    .child(
                        Button::new("download-current")
                            .accessibility_id("download-current")
                            .primary()
                            .rounded(px(9.))
                            .icon(if pending {
                                Glyph::FolderOpen
                            } else if draft {
                                Glyph::ArrowRight
                            } else if self.browser_failure.is_some() {
                                Glyph::RefreshCw
                            } else if self.batch.is_some() {
                                Glyph::ListPlus
                            } else if photos {
                                Glyph::Images
                            } else {
                                Glyph::Download
                            })
                            .label(name)
                            .tooltip(if self.browser_failure.is_some() {
                                "恢复网页"
                            } else if self.batch.is_some() {
                                "查看导入进度"
                            } else {
                                "保存当前作品  Ctrl + D"
                            })
                            .disabled(locked)
                            .loading(self.resolving.is_some() && self.batch.is_none())
                            .on_click(cx.listener(|this, _, w, cx| this.request_download(w, cx))),
                    )
                    .child(
                        Button::new("choose-quality")
                            .accessibility_id("choose-quality")
                            .accessibility_label("选择画质与保存内容")
                            .icon(Glyph::ChevronDown)
                            .primary()
                            .rounded(px(9.))
                            .tooltip("选择画质与保存内容  Ctrl + Shift + D")
                            .disabled(
                                locked
                                    || draft
                                    || self.resolving.is_some()
                                    || pending
                                    || self.batch.is_some()
                                    || self.browser_failure.is_some(),
                            )
                            .on_click(
                                cx.listener(|this, _, w, cx| {
                                    this.request_as(Intent::Choose, w, cx)
                                }),
                            ),
                    ),
            )
            .child(
                row()
                    .gap_0p5()
                    .child(
                        tool("downloads", Glyph::ListVideo, "下载列表  Ctrl + J")
                            .when(!compact, |b| b.label(count))
                            .when(compact && (active > 0 || failed > 0), |b| {
                                b.label(if active > 0 { active } else { failed }.to_string())
                            })
                            .selected(matches!(
                                self.panel,
                                Some(Panel::Downloads | Panel::Task(_))
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle(Panel::Downloads, cx);
                            })),
                    )
                    .child(
                        tool("settings", Glyph::Settings, "设置与账号  Ctrl + ,")
                            .selected(matches!(self.panel, Some(Panel::Settings | Panel::About)))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.toggle(Panel::Settings, cx)),
                            ),
                    ),
            )
    }

    fn footer(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let p = self.preview.as_ref();
        let summary = self.queue.summary();
        let active = summary.running + summary.waiting;
        let choice = self.preview_choice.as_ref();
        let title = p
            .map(|work| {
                if work.title.is_empty() && work.needs_detail {
                    "已定位当前作品".to_string()
                } else if work.title.is_empty() {
                    "未命名作品".to_string()
                } else {
                    clip(&work.title, 84)
                }
            })
            .unwrap_or_else(|| {
                if self.loading && self.feed_target.is_some() {
                    "正在读取当前作品详情…".to_owned()
                } else if self.loading {
                    "正在打开抖音…".to_owned()
                } else if self.player_visible {
                    "已找到视频，暂未确认作品".to_owned()
                } else {
                    "等待选择作品".to_owned()
                }
            });
        let done = self.local_copy;
        let show_status = self.warning
            || self.picking
            || self.validating
            || self.resolving.is_some()
            || self.last_saved.is_some()
            || self.status.starts_with("已")
            || self.status.starts_with("有 ");
        let subtitle = if !show_status && p.is_none() && self.player_visible && !self.loading {
            "稍等画面停稳，或将作品分享链接粘贴到地址栏".to_owned()
        } else if show_status || p.is_none() {
            if self.status.is_empty() {
                "在网页中打开作品，或粘贴分享文案".to_owned()
            } else {
                self.status.clone()
            }
        } else {
            p.map(|v| v.subtitle(choice, compact)).unwrap_or_default()
        };
        let badge = p.and_then(|p| {
            if p.image_count > 0 {
                Some("图集".to_string())
            } else {
                choice
                    .filter(|c| c.width.is_some() && c.height.is_some())
                    .map(|v| v.resolution())
            }
        });
        let title_content = row()
            .gap_1p5()
            .child(label(title).truncate().min_w_0())
            .when(done, |d| d.child(icon(Glyph::CircleCheck, ACTION, 14.)))
            .when_some(badge.filter(|_| !compact), |d, text| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .px_1p5()
                        .text_size(px(11.))
                        .text_color(tone(ACTION))
                        .bg(tone(TINT))
                        .child(text),
                )
            });
        let status = row()
            .gap_1p5()
            .when(self.warning, |d| {
                d.child(icon(Glyph::CircleAlert, ALERT, 14.))
            })
            .child(
                meta(subtitle)
                    .text_color(tone(if self.warning { ALERT } else { MUTED }))
                    .truncate()
                    .min_w_0()
                    .flex_1(),
            );
        let mut bar = row()
            .w_full()
            .h(px(62.))
            .px_4()
            .gap_3()
            .bg(tone(SHELL))
            .border_t_1()
            .border_color(tone(LINE))
            .child(art(
                self.thumbnail.as_ref(),
                p.is_some_and(|w| w.image_count > 0),
                34.,
                44.,
            ))
            .child(
                div()
                    .v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_0p5()
                    .child(title_content)
                    .child(status),
            );
        if active > 0 {
            let ratio = summary.fraction();
            let text = if summary.running == 1 && ratio.is_some() {
                format!("下载中  {:.0}%", ratio.unwrap_or_default() * 100.)
            } else {
                format!("{} 项下载中", summary.running)
            };
            let speed = if summary.rate > 0 {
                format!("{}/s", quality::size(summary.rate))
            } else if summary.waiting > 0 {
                format!("{} 项等待", summary.waiting)
            } else {
                "连接中".into()
            };
            let detail = if !compact && summary.waiting > 0 && summary.rate > 0 {
                format!("{speed}  ·  等待 {}", summary.waiting)
            } else {
                speed
            };
            let width = if compact { 150. } else { 230. };
            bar = bar.child(
                div()
                    .id("active-transfers")
                    .w(px(width))
                    .v_flex()
                    .gap_1p5()
                    .flex_shrink_0()
                    .px_2()
                    .py_1p5()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|d| d.bg(tone(LIFT)))
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .child(meta(text).text_color(tone(ACTION)))
                            .child(meta(detail).truncate().min_w_0()),
                    )
                    .child(track(ratio, ACTION))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.panel = Some(Panel::Downloads);
                        this.search.update(cx, |s, cx| s.set_value("", w, cx));
                        this.query.clear();
                        this.set_filter(Filter::Active, cx);
                    })),
            );
        } else if let Some(id) = self.last_saved.filter(|&id| self.queue.job(id).is_some()) {
            bar = bar.child(
                Button::new("last-saved")
                    .ghost()
                    .icon(Glyph::CircleCheck)
                    .label("查看结果")
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(Panel::Task(id), cx))),
            );
        } else if !compact && p.is_some() && !self.loading {
            bar = bar.child(
                Button::new("quality-preset")
                    .ghost()
                    .icon(Glyph::SlidersHorizontal)
                    .label(if p.is_some_and(|v| v.image_count > 0) {
                        "保存选项"
                    } else {
                        self.options.mode.label()
                    })
                    .tooltip("画质与保存内容")
                    .on_click(cx.listener(|this, _, w, cx| this.request_as(Intent::Choose, w, cx))),
            );
        }
        bar.child(div().h(px(22.)).w(px(1.)).bg(tone(LINE)))
            .when_some(self.dir.as_ref(), |d, path| {
                let short = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                d.child(
                    Button::new("open-downloads")
                        .ghost()
                        .accessibility_id("open-downloads")
                        .accessibility_label("打开下载目录")
                        .icon(Glyph::FolderOpen)
                        .when(!compact, |b| b.label(clip(&short, 15)))
                        .tooltip(path.display().to_string())
                        .on_click(cx.listener(|this, _, _, cx| this.open_directory(cx))),
                )
            })
            .child(self.change_dir("choose-directory", cx))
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
            .disabled(self.picking || self.validating || self.resolving.is_some() || self.closing)
            .on_click(cx.listener(|this, _, _, cx| this.choose_directory(cx)))
    }

    fn side_panel(&self, panel: Panel, narrow: bool, cx: &mut Context<Self>) -> Div {
        let title = match panel {
            Panel::Settings => "设置与账号",
            Panel::Downloads => "下载列表",
            Panel::Task(_) => "任务详情",
            Panel::Quality if self.duplicate.is_some() => "已有保存记录",
            Panel::Quality => "画质与保存内容",
            Panel::Import => "从链接导入",
            Panel::About => "关于与诊断",
        };
        div()
            .v_flex()
            .flex_shrink_0()
            .w(px(if narrow { 336. } else { 392. }))
            .h_full()
            .bg(tone(PANEL))
            .border_l_1()
            .border_color(tone(LINE))
            .child(
                row()
                    .h(px(56.))
                    .px_4()
                    .justify_between()
                    .when(
                        matches!(panel, Panel::About | Panel::Import | Panel::Task(_)),
                        |d| {
                            d.child(tool("back-panel", Glyph::ChevronLeft, "返回").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.confirm_clear = false;
                                    this.panel = Some(if this.panel == Some(Panel::About) {
                                        Panel::Settings
                                    } else {
                                        Panel::Downloads
                                    });
                                    cx.notify();
                                }),
                            ))
                        },
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(panel == Panel::Downloads, |d| {
                        d.child(
                            Button::new("import")
                                .accessibility_id("import")
                                .ghost()
                                .icon(Glyph::ListPlus)
                                .label("导入")
                                .tooltip("粘贴链接或导入 TXT")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.toggle(Panel::Import, cx)),
                                ),
                        )
                    })
                    .child(
                        tool("close-panel", Glyph::X, "关闭  Esc")
                            .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
                    ),
            )
            .child(rule())
            .when(panel == Panel::Settings, |d| {
                d.child(self.settings_panel(cx))
            })
            .when(panel == Panel::About, |d| d.child(self.about_panel(cx)))
            .when(panel == Panel::Quality, |d| d.child(self.quality_panel(cx)))
            .when(panel == Panel::Downloads, |d| {
                d.child(self.downloads_panel(cx))
            })
            .when(panel == Panel::Import, |d| d.child(self.import_panel(cx)))
            .when_some(
                if let Panel::Task(id) = panel {
                    Some(id)
                } else {
                    None
                },
                |d, id| d.child(self.job_details(id, cx)),
            )
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(1050.);
        let root = div()
            .v_flex()
            .size_full()
            .bg(tone(SHELL))
            .text_color(tone(INK))
            .font_family("Microsoft YaHei UI");
        if let Some(error) = &self.startup_error {
            return root
                .justify_center()
                .items_center()
                .gap_4()
                .child(icon(Glyph::CircleAlert, ALERT, 36.))
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("无法启动 DouyinDesk"),
                )
                .child(div().w(px(480.)).text_color(tone(SUB)).child(error.clone()))
                .child(
                    Button::new("runtime-help")
                        .primary()
                        .label("查看 WebView2 运行时")
                        .icon(Glyph::ExternalLink)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_url(
                                "https://developer.microsoft.com/microsoft-edge/webview2/",
                                cx,
                            )
                        })),
                );
        }
        root.capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            let typing = [&this.address, &this.path_input, &this.pattern, &this.search]
                .iter()
                .any(|s| s.read(cx).focus_handle(cx).is_focused(window))
                || this.links.read(cx).focus_handle(cx).is_focused(window);
            if key.key == "escape" {
                if this.address.focus_handle(cx).is_focused(window) || this.editing {
                    this.sync_address(window, cx);
                    window.blur(cx);
                    if let Some(view) = &this.webview {
                        let _ = view.read(cx).raw().focus();
                    }
                } else if typing {
                    window.blur(cx);
                } else if matches!(this.panel, Some(Panel::Task(_))) {
                    this.panel = Some(Panel::Downloads);
                    this.confirm_clear = false;
                } else {
                    this.close_panel(cx);
                }
                cx.stop_propagation();
                cx.notify();
            } else if let Some(action) = crate::desktop::shortcut(
                &key.key,
                key.modifiers.control,
                key.modifiers.shift,
                key.modifiers.alt,
            ) {
                if !key.modifiers.platform && (!typing || action == Shortcut::Address) {
                    cx.stop_propagation();
                    this.shortcut(action, window, cx);
                }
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
                        .bg(rgb(0x111218))
                        .children(self.webview.clone())
                        .when_some(self.browser_failure.as_ref(),|body,reason|{
                            body.bg(tone(FIELD)).v_flex().gap_3().items_center().justify_center().px_6()
                                .child(icon(Glyph::MonitorPlay,ALERT,31.))
                                .child(label("网页需要重新打开").text_size(px(18.)))
                                .child(meta(reason.clone()).text_center().max_w(px(390.)))
                                .child(row().flex_wrap().justify_center()
                                    .child(Button::new("recover-page").primary().accessibility_id("recover-page").icon(Glyph::RefreshCw)
                                        .label("恢复网页").on_click(cx.listener(|this,_,w,cx|{
                                            let url=this.current.clone();this.reconnect(&url,w,cx);
                                        })))
                                    .child(Button::new("webview-help").ghost().icon(Glyph::Settings).label("显示设置")
                                        .on_click(cx.listener(|this,_,_,cx|{this.panel=Some(Panel::Settings);this.settings_tab=2;cx.notify();}))))
                                .child(meta("反复出现黑屏时，可在通用设置中开启网页兼容模式。").text_center().max_w(px(400.)))
                                .child(Button::new("runtime-download").small().ghost().icon(Glyph::ExternalLink)
                                    .label("WebView2 运行时").on_click(cx.listener(|this,_,_,cx|this.open_url("https://developer.microsoft.com/microsoft-edge/webview2/",cx))))
                        })
                        .when(super::fixture_mode(), |body| {
                            body.flex().justify_center().items_center().child(
                                div()
                                    .v_flex()
                                    .gap_3()
                                    .items_center()
                                    .child(icon(Glyph::MonitorPlay, 0x8992a4, 36.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .text_color(rgb(0x8992a4))
                                            .child("离线界面测试 · 网页区域"),
                                    ),
                            )
                        }),
                )
                .when_some(self.panel, |row, p| {
                    row.child(self.side_panel(p, compact, cx))
                }),
        )
        .child(self.footer(compact, cx))
    }
}

use super::*;

fn setting(
    id: &'static str,
    title: &'static str,
    enabled: bool,
    change: fn(&mut library::Options, bool),
    cx: &mut Context<AppView>,
) -> Div {
    row()
        .w_full()
        .min_h(px(32.))
        .justify_between()
        .child(div().text_color(tone(SUB)).child(title))
        .child(
            Switch::new(id)
                .accessibility_id(id)
                .accessibility_label(title)
                .checked(enabled)
                .on_change(cx.listener(move |this, state: &bool, _, cx| {
                    this.option(|o| change(o, *state), cx)
                })),
        )
}

impl AppView {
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
                .text_color(tone(INK))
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
                                .text_color(tone(ALERT))
                                .child("无法使用这个位置"),
                        ),
                )
                .child(path_label(&problem.path))
                .child(div().text_color(tone(ALERT)).child(problem.reason.clone()))
                .when_some(self.pending_download.as_ref(), |body, request| {
                    body.child(div().text_color(tone(SUB)).child(format!(
                        "待下载 · {}",
                        if request.request.title.is_empty() {
                            "抖音视频".to_string()
                        } else {
                            clip(&request.request.title, 32)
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
                        .text_color(tone(MUTED))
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
                        .text_color(tone(ALERT))
                        .child(crate::runtime::LOW_MESSAGE),
                )
            })
            .when_some(self.dir.as_ref(), |body, dir| body.child(path_label(dir)))
            .when(self.dir.is_none(), |body| {
                body.child("首次下载时会询问保存位置，也可以现在选择。")
            })
            .when_some(self.preference_error.clone(), |body, reason| {
                body.child(div().text_color(tone(ALERT)).child(reason))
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

    pub(super) fn settings_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().v_flex().min_h_0().flex_1();
        if self.folder_problem.is_some() {
            return root.child(scroll("location-recovery").child(self.folder_section(cx)));
        }
        let tabs = row().gap_1().px_3().py_2().w_full().children(
            ["下载", "文件", "通用"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    Button::new(("settings-tab", i))
                        .accessibility_id(format!("settings-tab-{i}"))
                        .ghost()
                        .flex_1()
                        .label(name)
                        .selected(self.settings_tab == i)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings_tab = i;
                            cx.notify();
                        }))
                }),
        );
        let root = root.child(tabs).child(rule());
        let content = match self.settings_tab {
            1 => self.file_preferences(cx),
            2 => self.general_preferences(cx),
            _ => self.download_preferences(cx),
        };
        root.child(content).child(rule()).child(
            row()
                .px_4()
                .h(px(46.))
                .justify_between()
                .child(meta(concat!("DouyinDesk   ", env!("CARGO_PKG_VERSION"))))
                .child(
                    Button::new("about")
                        .ghost()
                        .small()
                        .accessibility_id("about")
                        .icon(Glyph::Info)
                        .label("关于与诊断")
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(Panel::About, cx))),
                ),
        )
    }

    fn download_preferences(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let o = &self.options;
        let modes = Mode::ALL;
        let mut buttons = div().v_flex().gap_1p5();
        for (i, pair) in modes.chunks(2).enumerate() {
            buttons = buttons.child(row().children(pair.iter().enumerate().map(|(j, &mode)| {
                Button::new(("mode", i * 2 + j))
                    .flex_1()
                    .label(mode.label())
                    .selected(o.mode == mode)
                    .when(o.mode == mode, |b| b.icon(Glyph::Check))
                    .on_click(cx.listener(move |this, _, _, cx| this.option(|o| o.mode = mode, cx)))
            })));
        }
        let limits = [0, 1, 2, 5, 10, 20];
        let limit = if o.limit == 0 {
            "不限".to_string()
        } else {
            format!("{} MB/s", o.limit)
        };
        let mut modes_desc = match o.mode {
            Mode::Best => "优先高分辨率与高帧率，直接保存可用的 MP4。",
            Mode::Compatible => "优先 H.264，便于在更多播放器中打开。",
            Mode::Small => "优先体积较小且分辨率适中的版本。",
            Mode::Ask => "每次保存前列出可用规格，由你选择。",
        }
        .to_string();
        if o.strict {
            modes_desc.push_str(" 目标规格不可用时停止。");
        }
        scroll("transfer-settings")
            .child(
                stack()
                    .child(section(Glyph::SlidersHorizontal, "默认画质"))
                    .child(buttons)
                    .child(meta(modes_desc))
                    .child(setting(
                        "strict-quality",
                        "不自动降低分辨率或帧率",
                        o.strict,
                        |o, v| o.strict = v,
                        cx,
                    )),
            )
            .child(rule())
            .child(
                stack()
                    .child(section(Glyph::Gauge, "传输"))
                    .child(row().justify_between().child("并行任务").child(
                        ButtonGroup::new("workers").children([1usize, 2, 3, 4, 5].map(|n| {
                            Button::new(("workers", n))
                                .small()
                                .label(n.to_string())
                                .selected(o.workers == n)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.option(|o| o.workers = n, cx)
                                }))
                        })),
                    ))
                    .child(
                        row().justify_between().child("单任务限速").child(
                            Button::new("limit")
                                .ghost()
                                .icon(Glyph::Gauge)
                                .label(limit)
                                .tooltip("切换不限、1、2、5、10、20 MB/s")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let i = limits
                                        .iter()
                                        .position(|n| *n == this.options.limit)
                                        .unwrap_or(0);
                                    this.option(|o| o.limit = limits[(i + 1) % limits.len()], cx);
                                })),
                        ),
                    )
                    .child(setting(
                        "resume",
                        "退出后保留未完成的任务",
                        o.resume,
                        |o, v| o.resume = v,
                        cx,
                    ))
                    .child(meta(
                        "新任务使用当前设置。服务器无法确认资源一致时，继续下载会从头开始。",
                    )),
            )
            .child(rule())
            .child(self.folder_section(cx))
    }

    fn filename_preview(&self, pattern: &str) -> String {
        if !naming::valid_template(pattern.trim()) {
            return "至少保留一个可用字段，不能包含文件夹分隔符或 Windows 保留符号。".into();
        }
        let gallery = self.preview.as_ref().is_some_and(|p| p.image_count > 0);
        let request = if let Some(p) = &self.preview {
            crate::quality::DownloadRequest {
                title: p.title.clone(),
                author: p.author.clone(),
                aweme_id: p.aweme_id.clone(),
                published: p.published,
                images: if gallery {
                    vec![Vec::new()]
                } else {
                    Vec::new()
                },
                ..Default::default()
            }
        } else {
            crate::quality::DownloadRequest {
                title: "海边的日落".into(),
                author: "示例作者".into(),
                aweme_id: "1234567890".into(),
                ..Default::default()
            }
        };
        let choice = self.preview_choice.as_ref();
        let media = crate::media::Media {
            width: choice.and_then(|c| c.width).unwrap_or(1080),
            height: choice.and_then(|c| c.height).unwrap_or(1920),
            fps: choice.and_then(|c| c.fps).unwrap_or(30.),
            codec: choice
                .map(|c| c.codec_name())
                .filter(|s| !s.is_empty())
                .unwrap_or("H.264")
                .into(),
            ..Default::default()
        };
        let folder = self.dir.as_deref().unwrap_or(std::path::Path::new(""));
        let example = self.preview.is_none();
        let mut template = pattern.trim().to_owned();
        if !example && !gallery {
            if choice.is_none_or(|c| c.width.is_none() || c.height.is_none()) {
                template = template.replace("{分辨率}", "待检测分辨率");
            }
            if choice.is_none_or(|c| c.fps.is_none()) {
                template = template.replace("{帧率}", "待检测帧率");
            }
            if choice.is_none_or(|c| c.codec_name().is_empty()) {
                template = template.replace("{编码}", "待检测编码");
            }
        }
        let mut filename = String::new();
        if self.options.by_author {
            let creator = naming::safe(&request.author, 50);
            filename.push_str(if creator.is_empty() {
                "未署名"
            } else {
                &creator
            });
            filename.push('\\');
        }
        let actual_folder = folder.join(&filename);
        let name = if naming::valid_template(&template) {
            naming::stem(
                &actual_folder,
                &request,
                &template,
                (!gallery).then_some(&media),
            )
        } else {
            template
        };
        filename.push_str(&name);
        if !gallery {
            filename.push_str(".mp4");
        } else {
            filename.push('\\');
        }
        let mut display = String::new();
        for (i, c) in filename.chars().enumerate() {
            if i > 0 && i % 16 == 0 {
                display.push('\u{200b}');
            }
            display.push(c);
        }
        display
    }
    fn file_preferences(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let o = &self.options;
        let pattern = self.pattern.read(cx).value();
        let is_valid = naming::valid_template(pattern.trim());
        let sample = self.filename_preview(&pattern);
        let changed = pattern.trim() != o.template;
        scroll("file-settings").child(
            stack()
                .child(section(Glyph::FileText, "文件与附加内容"))
                .child(setting(
                    "group-author",
                    "按作者创建文件夹",
                    o.by_author,
                    |o, v| o.by_author = v,
                    cx,
                ))
                .child(
                    row()
                        .justify_between()
                        .child(meta("命名模板"))
                        .when(changed, |d| {
                            d.child(meta("尚未应用").text_color(tone(ALERT)))
                        }),
                )
                .child(
                    Input::new(&self.pattern)
                        .accessibility_id("naming")
                        .aria_label("文件名模板"),
                )
                .child(
                    div()
                        .v_flex()
                        .p_3()
                        .gap_1()
                        .rounded(px(8.))
                        .bg(tone(FIELD))
                        .child(
                            meta(if !is_valid {
                                "模板无效"
                            } else if self.preview.is_some() {
                                "当前作品预览 · 以文件实测为准"
                            } else {
                                "示例文件名"
                            })
                            .text_color(tone(if is_valid {
                                ACTION
                            } else {
                                ALERT
                            })),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(21.))
                                .text_color(tone(INK))
                                .child(sample),
                        ),
                )
                .child(
                    row()
                        .child(
                            Button::new("pattern-next")
                                .ghost()
                                .small()
                                .label("切换预设")
                                .icon(Glyph::RotateCw)
                                .on_click(cx.listener(|this, _, w, cx| {
                                    let current = this.pattern.read(cx).value();
                                    let index = library::TEMPLATES
                                        .iter()
                                        .position(|s| *s == current.as_ref())
                                        .map_or(0, |i| (i + 1) % library::TEMPLATES.len());
                                    this.pattern.update(cx, |s, cx| {
                                        s.set_value(library::TEMPLATES[index], w, cx)
                                    });
                                    cx.notify();
                                })),
                        )
                        .when(changed, |d| {
                            d.child(
                                Button::new("undo-template")
                                    .small()
                                    .ghost()
                                    .label("还原")
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        let pattern = this.options.template.clone();
                                        this.pattern
                                            .update(cx, |s, cx| s.set_value(pattern, w, cx));
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            Button::new("apply-template")
                                .small()
                                .primary()
                                .label("应用模板")
                                .disabled(!is_valid || !changed)
                                .on_click(cx.listener(|this, _, w, cx| {
                                    let text = this.pattern.read(cx).value();
                                    this.use_template(text.to_string(), w, cx);
                                })),
                        ),
                )
                .child(meta("点选字段追加到模板，按 Enter 应用"))
                .child(
                    row().gap_1().flex_wrap().children(
                        crate::naming::PARTS
                            .into_iter()
                            .enumerate()
                            .map(|(i, name)| {
                                Button::new(("insert-token", i))
                                    .small()
                                    .ghost()
                                    .label(name)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        let input = this.pattern.read(cx).value();
                                        let next = format!("{input}{{{name}}}");
                                        if next.chars().count() <= 160 {
                                            this.pattern
                                                .update(cx, |s, cx| s.set_value(next, w, cx));
                                            cx.notify();
                                        } else {
                                            this.warn("模板最多 160 个字符", cx);
                                        }
                                    }))
                            }),
                    ),
                )
                .child(setting(
                    "extra-cover",
                    "同时保存封面",
                    o.save_cover,
                    |o, v| o.save_cover = v,
                    cx,
                ))
                .child(setting(
                    "extra-text",
                    "同时保存文案 TXT",
                    o.save_text,
                    |o, v| o.save_text = v,
                    cx,
                ))
                .child(setting(
                    "extra-json",
                    "同时保存作品信息 JSON",
                    o.save_json,
                    |o, v| o.save_json = v,
                    cx,
                )),
        )
    }

    fn general_preferences(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let o = &self.options;
        scroll("general-settings")
            .child(
                stack()
                    .child(section(Glyph::Monitor, "外观与行为"))
                    .child(
                        row().children(
                            [Appearance::Dark, Appearance::Light, Appearance::System]
                                .into_iter()
                                .enumerate()
                                .map(|(i, mode)| {
                                    Button::new(("appearance", i))
                                        .flex_1()
                                        .label(mode.label())
                                        .selected(o.appearance == mode)
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.option(|o| o.appearance = mode, cx);
                                            theme(mode, Some(w), cx);
                                        }))
                                }),
                        ),
                    )
                    .child(setting(
                        "software-rendering",
                        "网页兼容模式",
                        o.software_rendering,
                        |o, v| o.software_rendering = v,
                        cx,
                    ))
                    .child(meta(if self.software_mode != o.software_rendering {
                        "关闭所有 DouyinDesk 窗口后重新打开，新的显示设置才会生效。"
                    } else if self.software_mode {
                        "已请求 WebView2 使用软件渲染。播放高清视频时可能占用更多 CPU。"
                    } else {
                        "网页黑屏或反复闪退时可尝试。仅影响内置网页，重启后生效。"
                    }))
                    .child(setting(
                        "tray",
                        "最小化到系统托盘",
                        o.tray,
                        |o, v| o.tray = v,
                        cx,
                    ))
                    .child(setting(
                        "notifications",
                        "后台下载完成时通知我",
                        o.notify,
                        |o, v| o.notify = v,
                        cx,
                    ))
                    .child(setting(
                        "remember-history",
                        "保留本地下载历史",
                        o.history,
                        |o, v| o.history = v,
                        cx,
                    ))
                    .child(meta("关闭后不再保留已完成记录。清除记录不会删除作品。")),
            )
            .child(rule())
            .child(
                stack()
                    .child(section(Glyph::ShieldCheck, "抖音账号"))
                    .child("在抖音网页中登录、切换或退出账号。登录状态由本机 WebView2 管理。")
                    .child(meta("程序不会将登录凭据或签名地址写入历史。")),
            )
    }

    pub(super) fn about_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let release = "https://github.com/LZZLHY/DouyinDesk/releases/latest";
        scroll("about-info")
            .child(stack().child(row().gap_3()
                .child(img(std::sync::Arc::new(Image::from_bytes(ImageFormat::Png,include_bytes!("../../assets/icon.png").to_vec()))).size(px(48.)))
                .child(div().v_flex().gap_0p5().child(label("DouyinDesk")).child(meta(concat!("版本 ",env!("CARGO_PKG_VERSION"),"    ·    Windows x64")))))
                .child("浏览抖音，保存自己发布或有权使用的作品。")
                .child(row()
                    .child(Button::new("check-update").icon(Glyph::RefreshCw).label("检查更新").loading(self.checking)
                        .on_click(cx.listener(|this,_,_,cx|this.update_check(cx))))
                    .child(Button::new("release").ghost().icon(Glyph::ExternalLink).label("发行说明")
                        .on_click(cx.listener(move|this,_,_,cx|this.open_url(release,cx)))))
                .when_some(self.update_message.clone(),|d,msg|d.child(meta(msg))))
            .child(rule())
            .child(stack().child(section(Glyph::Activity,"本机诊断"))
                .child(meta("检查运行环境和保存位置，报告不包含网址、账号或完整路径。"))
                .when_some(self.diag.clone(),|d,t|d.child(div().bg(tone(FIELD)).rounded(px(8.)).p_3().child(t)))
                .child(row().child(Button::new("diagnose").icon(Glyph::ScanLine).label("开始检查")
                    .on_click(cx.listener(|this,_,_,cx|this.diagnostics(cx))))
                    .when_some(self.diag.clone(),|d,text|d.child(Button::new("copy-diag").ghost().icon(Glyph::Copy).label("复制报告")
                        .on_click(cx.listener(move|this,_,_,cx|this.copy_text(text.clone(),cx)))))))
            .child(rule())
            .child(stack().child(section(Glyph::Keyboard,"键盘快捷键"))
                .children([("保存当前作品","Ctrl + D"),("选择画质","Ctrl + Shift + D"),("下载列表","Ctrl + J"),("设置与账号","Ctrl + ,"),
                    ("聚焦地址栏","Ctrl + L"),("刷新网页","Ctrl + R"),("后退或前进","Alt + ← / →"),("关闭面板","Esc")].map(|(a,b)|
                    row().justify_between().child(a).child(meta(b)))))
            .child(rule())
            .child(stack().child(section(Glyph::Info,"开源与反馈"))
                .child("参考 JoeanAmier 的 DouK-Downloader 5.8。采用 GPL 第 3 版许可，不提供担保。")
                .child(meta("© 2026 DouyinDesk 贡献者"))
                .child(row().flex_wrap()
                    .child(Button::new("license").ghost().small().icon(Glyph::FileText).label("开源许可").on_click(cx.listener(|this,_,_,cx|this.show_licenses(cx))))
                    .child(Button::new("project").ghost().small().icon(Glyph::ExternalLink).label("源码").on_click(cx.listener(|this,_,_,cx|this.open_url(env!("CARGO_PKG_REPOSITORY"),cx))))
                    .child(Button::new("issues").ghost().small().icon(Glyph::ExternalLink).label("反馈").on_click(cx.listener(|this,_,_,cx|this.open_url("https://github.com/LZZLHY/DouyinDesk/issues",cx))))))
    }
}

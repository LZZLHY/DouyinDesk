use super::*;

impl AppView {
    pub(super) fn quality_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = scroll("quality-options");
        let r = self
            .duplicate
            .as_ref()
            .map(|p| &p.request)
            .or(self.chosen.as_ref());
        let Some(request) = r else {
            return body.child(meta("正在等待作品，请回到网页重新选择。"));
        };
        let mut summary = vec![];
        if !request.author.is_empty() {
            summary.push(format!("@{}", clip(&request.author, 24)));
        }
        if request.images.is_empty() {
            if request.duration > 0 {
                summary.push(quality::clock(request.duration));
            }
        } else {
            summary.push(format!("{} 张图片", request.images.len()));
        }
        let cover = self
            .preview
            .as_ref()
            .filter(|p| p.aweme_id == request.aweme_id)
            .and(self.thumbnail.as_ref());
        body = body
            .child(
                row()
                    .gap_3()
                    .child(art(cover, !request.images.is_empty(), 54., 70.))
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(label(clip(request.title(), 52)).line_clamp(2))
                            .child(meta(summary.join(" · ")).truncate())
                            .child(meta(format!("ID  {}", request.aweme_id)).truncate()),
                    ),
            )
            .child(rule());
        if let Some(pending) = &self.duplicate {
            if let Some(saved) = self
                .duplicate_id
                .and_then(|id| self.queue.job(id))
                .and_then(|j| {
                    if let State::Saved(s) = &j.state {
                        Some(s)
                    } else {
                        None
                    }
                })
                .or_else(|| self.queue.existing(&request.aweme_id, pending.plan.export))
            {
                let path = saved.path.clone();
                let mut detail = stack()
                    .child(section(Glyph::CircleCheck, "之前已保存"))
                    .child(saved.quality.clone())
                    .child(meta(naming::timestamp(saved.at)))
                    .child(meta(path.display().to_string().replace('\\', "\\\u{200b}")))
                    .child(
                        Button::new("show-existing")
                            .icon(Glyph::FolderSearch)
                            .label("定位原文件")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.file_action(
                                    path.clone(),
                                    crate::actions::FileAction::Reveal,
                                    cx,
                                )
                            })),
                    );
                if pending.plan.export == Export::Work {
                    if let Some(candidate) =
                        quality::rank(&request.candidates, pending.plan.mode, request.duration)
                            .into_iter()
                            .find(|c| {
                                pending
                                    .plan
                                    .variant
                                    .as_ref()
                                    .is_none_or(|v| *v == c.variant())
                            })
                    {
                        detail = detail.child(meta(format!("本次可用   {}", candidate.label())));
                    }
                }
                body = body.child(detail);
            }
            return body
                .child(meta("重新保存会自动编号，原文件保持不变。"))
                .child(
                    row()
                        .child(
                            Button::new("keep-original")
                                .flex_1()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
                        )
                        .child(
                            Button::new("save-another")
                                .accessibility_id("save-another")
                                .primary()
                                .flex_1()
                                .label("再存一份")
                                .on_click(cx.listener(|this, _, _, cx| this.accept_duplicate(cx))),
                        ),
                );
        }
        if request.images.is_empty() {
            let mut list = quality::rank(&request.candidates, self.options.mode, request.duration);
            let mut keys = Vec::new();
            list.retain(|c| {
                let key = c.variant();
                if keys.contains(&key) {
                    false
                } else {
                    keys.push(key);
                    true
                }
            });
            if !list.is_empty() {
                let mode = if self.options.mode == Mode::Ask {
                    Mode::Best
                } else {
                    self.options.mode
                };
                let mut choices = stack()
                    .child(section(Glyph::SlidersHorizontal, "保存视频"))
                    .child(
                        Button::new("choose-auto")
                            .accessibility_id("choose-auto")
                            .primary()
                            .large()
                            .icon(Glyph::Download)
                            .label(format!("自动选择 · {}", mode.label()))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.choose(Export::Work, None, cx)),
                            ),
                    )
                    .child(meta("指定某一档后，仅保存符合该规格的文件。"));
                for (i, c) in list.into_iter().enumerate() {
                    let variant = c.variant();
                    let row_variant = variant.clone();
                    let mut fields = Vec::new();
                    if let Some(n) = c.fps {
                        fields.push(format!("{} fps", quality::fps(n)));
                    }
                    if !c.codec_name().is_empty() {
                        fields.push(c.codec_name().to_string());
                    }
                    if let Some(rate) = c.bitrate {
                        fields.push(quality::bitrate(rate));
                    }
                    if fields.is_empty() {
                        fields.push("以下载后的检测结果为准".to_owned());
                    }
                    let bytes = c.estimated_size(request.duration).map(|n| {
                        format!(
                            "{}{}",
                            if c.size.is_some() { "" } else { "约 " },
                            quality::size(n)
                        )
                    });
                    choices = choices.child(
                        row()
                            .id(("quality-line", i))
                            .cursor_pointer()
                            .p_3()
                            .gap_2()
                            .bg(tone(if i == 0 { TINT } else { LIFT }))
                            .hover(|d| d.bg(tone(LINE)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose(Export::Work, Some(row_variant.clone()), cx)
                            }))
                            .rounded(px(9.))
                            .child(
                                div()
                                    .v_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .gap_0p5()
                                    .child(
                                        row()
                                            .child(label(c.resolution()).text_color(tone(
                                                if i == 0 { ACTION } else { INK },
                                            )))
                                            .when(i == 0, |d| {
                                                d.child(meta("推荐").text_color(tone(ACTION)))
                                            }),
                                    )
                                    .child(meta(fields.join(" · "))),
                            )
                            .when_some(bytes, |d, n| d.child(meta(n)))
                            .child(
                                Button::new(("variant", i))
                                    .accessibility_id(format!("variant-{i}"))
                                    .accessibility_label(format!("下载 {}", c.label()))
                                    .ghost()
                                    .icon(Glyph::ArrowDownToLine)
                                    .tooltip(format!("仅下载 {}", c.label()))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.choose(Export::Work, Some(variant.clone()), cx)
                                    })),
                            ),
                    );
                }
                body = body.child(choices).child(rule());
            } else {
                body = body.child(meta("此作品没有可保存的完整 MP4，可单独保存其他内容。"));
            }
        } else {
            body = body
                .child(
                    Button::new("whole-gallery")
                        .primary()
                        .icon(Glyph::Images)
                        .label(format!("按顺序保存全部 {} 张图片", request.images.len()))
                        .on_click(
                            cx.listener(|this, _, _, cx| this.choose(Export::Work, None, cx)),
                        ),
                )
                .child(rule());
        }
        body.child(
            stack()
                .child(section(Glyph::FileDown, "单独保存"))
                .children(
                    [
                        (
                            "just-cover",
                            Export::Cover,
                            Glyph::Image,
                            "封面图片",
                            request.cover.is_empty(),
                        ),
                        (
                            "just-text",
                            Export::Text,
                            Glyph::FileText,
                            "作品文案 · TXT",
                            request.title.is_empty(),
                        ),
                        (
                            "just-info",
                            Export::Json,
                            Glyph::ClipboardList,
                            "作品信息 · JSON",
                            false,
                        ),
                    ]
                    .map(|(id, kind, glyph, title, disabled)| {
                        Button::new(id)
                            .accessibility_id(id)
                            .icon(glyph)
                            .label(title)
                            .disabled(disabled)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.choose(kind, None, cx)),
                            )
                    }),
                ),
        )
    }

    pub(super) fn import_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::batch::ImportState;
        let mut d =
            scroll("import-links").on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                this.drop_links(paths.paths(), w, cx)
            }));
        if let Some(b) = &self.batch {
            let (title,message)=match b.state{
                ImportState::Resolving=>("正在识别作品","依次打开已提供的链接。已加入队列的任务可在下载列表中查看。"),
                ImportState::Limited=>("已暂停网络任务","服务要求稍后重试。已排队的网络任务也已暂停，等待你手动继续。"),
                ImportState::Paused=>("导入已暂停","已加入的任务仍会继续下载。继续导入会从当前链接开始。"),
                ImportState::Full=>("等待队列空位","未完成任务已达 12 项，有空位后自动继续。可先在列表中继续或取消已暂停的任务。"),
                ImportState::NeedsAttention=>("等待确认","请在网页中检查作品、登录状态或验证提示。确认可以访问后重新打开，也可以跳过这一条。"),
            };
            let active = b.is_active() || b.state == ImportState::Full;
            let hint = b
                .target
                .as_ref()
                .map(|id| format!("作品 ID  {id}"))
                .unwrap_or_else(|| "正在核对分享短链".to_string());
            d = d
                .child(
                    stack()
                        .child(section(Glyph::ListVideo, title))
                        .child(
                            row()
                                .justify_between()
                                .child(label(format!(
                                    "第 {} 条，共 {} 条",
                                    (b.completed() + 1).min(b.total),
                                    b.total
                                )))
                                .child(meta(format!(
                                    "还剩 {} 条",
                                    b.total.saturating_sub(b.completed())
                                ))),
                        )
                        .child(
                            Progress::new("import-progress")
                                .small()
                                .color(tone(ACTION))
                                .value(b.completed() as f32 / b.total as f32 * 100.),
                        )
                        .child(meta(format!(
                            "已加入 {} 项    ·    已跳过 {} 项",
                            b.successes, b.skipped
                        ))),
                )
                .child(rule())
                .child(stack().child(meta(hint)).child(message))
                .when(self.warning, |d| {
                    d.child(meta(self.status.clone()).text_color(tone(ALERT)))
                })
                .when(!active, |d| {
                    d.child(
                        row()
                            .child(
                                Button::new("retry-link")
                                    .primary()
                                    .flex_1()
                                    .icon(Glyph::Play)
                                    .label(
                                        if matches!(
                                            b.state,
                                            ImportState::Paused | ImportState::Limited
                                        ) {
                                            "继续导入"
                                        } else {
                                            "重新打开"
                                        },
                                    )
                                    .on_click(cx.listener(|this, _, w, cx| this.next_link(w, cx))),
                            )
                            .child(
                                Button::new("skip-link")
                                    .flex_1()
                                    .label("跳过这条")
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.advance_batch(false, w, cx)
                                    })),
                            ),
                    )
                })
                .when(active, |d| {
                    d.child(
                        Button::new("pause-import")
                            .accessibility_id("pause-import")
                            .icon(Glyph::Pause)
                            .disabled(self.picking || self.pending_download.is_some())
                            .label("暂停导入")
                            .on_click(cx.listener(|this, _, _, cx| this.pause_import(cx))),
                    )
                })
                .child(
                    Button::new("show-queue")
                        .ghost()
                        .icon(Glyph::ListVideo)
                        .label("查看下载列表")
                        .on_click(cx.listener(|this, _, _, cx| this.toggle(Panel::Downloads, cx))),
                )
                .child(
                    Button::new("stop-import")
                        .ghost()
                        .label("停止导入，保留已加入任务")
                        .disabled(self.picking || self.pending_download.is_some())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stop_import();
                            this.info("已停止导入", cx);
                        })),
                );
            return d;
        }
        let count = self
            .import_review
            .as_ref()
            .map(|r| r.links.len())
            .unwrap_or(0);
        let remaining = crate::queue::MAX_ACTIVE.saturating_sub(self.queue.pending());
        let action = if count > 0 {
            format!("导入 {count} 个作品")
        } else {
            "导入并下载".to_owned()
        };
        let mut input = stack()
            .child(
                row()
                    .justify_between()
                    .child(section(Glyph::Link2, "作品链接"))
                    .child(
                        Button::new("import-file")
                            .accessibility_id("import-file")
                            .ghost()
                            .small()
                            .icon(Glyph::FileInput)
                            .label("读取 TXT")
                            .on_click(cx.listener(|this, _, w, cx| this.import_file(w, cx))),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(130.))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .child(
                        Textarea::new(&self.links)
                            .h(px(130.))
                            .accessibility_id("import-input")
                            .aria_label("作品链接与分享文案"),
                    ),
            )
            .child(
                row()
                    .justify_between()
                    .child(
                        meta(if count == 0 {
                            "粘贴分享文案或拖入 TXT，最多 100 条".to_string()
                        } else {
                            format!("已识别 {count} 个作品")
                        })
                        .min_w_0()
                        .truncate()
                        .flex_1(),
                    )
                    .child(
                        Button::new("clear-input")
                            .ghost()
                            .small()
                            .label("清空")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.links.update(cx, |s, cx| s.set_value("", w, cx));
                                this.review_input(cx);
                                cx.notify();
                            })),
                    ),
            );
        match &self.import_review {
            Ok(report) if count > 0 => {
                let mut notes = Vec::new();
                if report.repeated > 0 {
                    notes.push(format!("已去重 {} 条", report.repeated));
                }
                if report.rejected > 0 {
                    notes.push(format!("忽略 {} 条非作品链接", report.rejected));
                }
                if count > remaining {
                    notes.push(format!("分批处理，当前可加入 {remaining} 项"));
                }
                if !notes.is_empty() {
                    input = input.child(meta(notes.join(" · ")).text_color(tone(ACTION)));
                }
            }
            Err(why) => input = input.child(meta(*why).text_color(tone(ALERT))),
            _ => {}
        }
        d=d.child(input).child(stack().child(Button::new("import-now").accessibility_id("import-now").primary().large().icon(Glyph::ListPlus)
            .label(action).disabled(self.busy() || count==0)
            .on_click(cx.listener(|this,_,w,cx|{let text=this.links.read(cx).value();this.import(&text,w,cx);})))
            .child(meta("在当前网页逐条打开。已保存且文件完整的作品会跳过。选择每次询问时，导入使用最高画质。")));
        if let Ok(report) = &self.import_review {
            if !report.links.is_empty() {
                let pages = count.div_ceil(5);
                let page = self.import_page.min(pages - 1);
                let small =
                    report
                        .links
                        .iter()
                        .enumerate()
                        .skip(page * 5)
                        .take(5)
                        .map(|(i, link)| {
                            let id = crate::navigation::work_id(link);
                            let photo = link.contains("/note/");
                            let title = if let Some(id) = id {
                                format!("{} · {id}", if photo { "图集" } else { "作品" })
                            } else {
                                "分享短链 · 打开后核对".into()
                            };
                            row()
                                .child(meta(format!("{:02}", i + 1)).w(px(21.)))
                                .child(icon(
                                    if photo { Glyph::Images } else { Glyph::Link2 },
                                    MUTED,
                                    14.,
                                ))
                                .child(
                                    meta(title)
                                        .text_color(tone(SUB))
                                        .truncate()
                                        .min_w_0()
                                        .flex_1(),
                                )
                                .child(
                                    Button::new(("omit-link", i))
                                        .small()
                                        .ghost()
                                        .icon(Glyph::X)
                                        .accessibility_label("从本批移除")
                                        .tooltip("从本批移除，输入框会整理为链接列表")
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            if let Ok(mut r) = crate::navigation::review_links(
                                                &this.links.read(cx).value(),
                                            ) {
                                                if i < r.links.len() {
                                                    r.links.remove(i);
                                                    let value = r.links.join("\n");
                                                    this.links.update(cx, |s, cx| {
                                                        s.set_value(value, w, cx)
                                                    });
                                                    this.review_input(cx);
                                                }
                                            }
                                        })),
                                )
                        });
                d = d.child(rule()).child(
                    stack()
                        .child(
                            row()
                                .justify_between()
                                .child(section(Glyph::ClipboardList, "导入预览"))
                                .when(pages > 1, |d| {
                                    d.child(
                                        row()
                                            .gap_1()
                                            .child(
                                                tool("prev-page", Glyph::ChevronLeft, "上一页")
                                                    .small()
                                                    .disabled(page == 0)
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.import_page =
                                                                page.saturating_sub(1);
                                                            cx.notify();
                                                        },
                                                    )),
                                            )
                                            .child(meta(format!("{} / {pages}", page + 1)))
                                            .child(
                                                tool("next-page", Glyph::ChevronRight, "下一页")
                                                    .small()
                                                    .disabled(page + 1 >= pages)
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.import_page =
                                                                (page + 1).min(pages - 1);
                                                            cx.notify();
                                                        },
                                                    )),
                                            ),
                                    )
                                }),
                        )
                        .children(small),
                );
            }
        }
        d.child(meta(
            "仅保存自己发布或已获授权的作品。未处理的链接不会写入历史。",
        ))
    }
}

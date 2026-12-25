use super::*;
use crate::actions::FileAction;
use crate::network::Kind;

fn action(id: (&'static str, usize), glyph: Glyph, name: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .icon(glyph)
        .accessibility_id(format!("{}-{}", id.0, id.1))
        .accessibility_label(name)
        .tooltip(name)
        .small()
}
fn kind(job: &Job) -> &'static str {
    match job.plan.export {
        Export::Cover => "封面",
        Export::Json => "作品信息",
        Export::Text => "文案",
        Export::Work if !job.request.images.is_empty() => "图集",
        _ => "视频",
    }
}
fn state_text(state: &State) -> (Glyph, u32, &'static str) {
    match state {
        State::Waiting => (Glyph::Clock, MUTED, "等待"),
        State::Running { signal, .. } if signal.check().is_err_and(|e| e.kind == Kind::Paused) => {
            (Glyph::Pause, SUB, "正在暂停")
        }
        State::Running { signal, .. } if signal.check().is_err() => {
            (Glyph::CircleStop, SUB, "正在取消")
        }
        State::Running { .. } => (Glyph::ArrowDownToLine, ACTION, "下载中"),
        State::Saved(s) if s.warning.is_some() => (Glyph::CircleAlert, ALERT, "已保存"),
        State::Saved(_) => (Glyph::CircleCheck, ACTION, "已保存"),
        State::Paused(_) => (Glyph::CirclePause, SUB, "已暂停"),
        State::Failed(_) => (Glyph::CircleAlert, ERROR, "失败"),
        State::Cancelled => (Glyph::CircleX, MUTED, "已取消"),
    }
}
impl AppView {
    fn commands(&self, job: &Job, expanded: bool, cx: &mut Context<Self>) -> Div {
        let id = job.id;
        let source = job.request.page();
        let copy = source.clone();
        let mut commands = row()
            .gap_0p5()
            .child(
                action(("original", id), Glyph::ArrowUpRight, "打开原作品")
                    .on_click(cx.listener(move |this, _, w, cx| this.navigate(&source, w, cx))),
            )
            .child(
                action(("copy-link", id), Glyph::Link2, "复制作品链接")
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_text(copy.clone(), cx))),
            );
        if !expanded {
            commands = commands.child(
                action(("details", id), Glyph::Info, "任务详情")
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(Panel::Task(id), cx))),
            );
        }
        match &job.state {
            State::Saved(s) => {
                let path = s.path.clone();
                let reveal = path.clone();
                let open = path.clone();
                commands = commands
                    .child(action(("copy-file", id), Glyph::Copy, "复制文件").on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.file_action(path.clone(), FileAction::Copy, cx)
                        }),
                    ))
                    .child(div().flex_1())
                    .child(
                        action(("open-file", id), Glyph::Play, "打开")
                            .label("打开")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.file_action(open.clone(), FileAction::Open, cx)
                            })),
                    )
                    .child(
                        action(("reveal", id), Glyph::FolderSearch, "定位文件")
                            .label("定位文件")
                            .tooltip(s.path.display().to_string())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.file_action(reveal.clone(), FileAction::Reveal, cx)
                            })),
                    );
            }
            State::Waiting | State::Running { .. } => {
                commands = commands
                    .child(div().flex_1())
                    .when(
                        matches!(job.state, State::Waiting)
                            && self
                                .queue
                                .jobs
                                .iter()
                                .find(|j| matches!(j.state, State::Waiting))
                                .is_some_and(|first| first.id != id),
                        |d| {
                            d.child(
                                action(("promote", id), Glyph::ArrowUpToLine, "移到队首")
                                    .label("优先")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.queue.promote(id) {
                                            this.persist();
                                            this.info("已移到等待队列首位", cx);
                                        }
                                    })),
                            )
                        },
                    )
                    .child(
                        action(("pause", id), Glyph::Pause, "暂停")
                            .label("暂停")
                            .on_click(cx.listener(move |this, _, _, cx| this.pause(id, cx))),
                    )
                    .child(
                        action(("cancel", id), Glyph::CircleStop, "取消")
                            .label("取消")
                            .on_click(cx.listener(move |this, _, _, cx| this.cancel(id, cx))),
                    );
            }
            _ => {
                let (name, icon) = match &job.state {
                    State::Paused(_) if job.needs_page() => ("重新识别", Glyph::RefreshCw),
                    State::Paused(_) => ("继续", Glyph::Play),
                    State::Failed(e) if e.kind == Kind::Local => (e.action(), Glyph::FolderInput),
                    State::Failed(e) => (e.action(), Glyph::RotateCcw),
                    State::Cancelled if job.needs_page() => ("重新识别", Glyph::RefreshCw),
                    _ => ("重新下载", Glyph::RotateCcw),
                };
                commands = commands
                    .child(div().flex_1())
                    .when(matches!(job.state, State::Paused(_)), |d| {
                        d.child(
                            action(("cancel", id), Glyph::CircleStop, "取消")
                                .label("取消")
                                .on_click(cx.listener(move |this, _, _, cx| this.cancel(id, cx))),
                        )
                    })
                    .child(
                        action(("retry", id), icon, name)
                            .label(name)
                            .disabled(
                                self.busy()
                                    || self
                                        .batch
                                        .as_ref()
                                        .is_some_and(crate::batch::Batch::is_active),
                            )
                            .on_click(cx.listener(move |this, _, w, cx| this.retry(id, w, cx))),
                    );
            }
        }

        commands
    }
    fn job_row(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let id = job.id;
        let (glyph, color, status) = state_text(&job.state);
        let creator = if job.request.author.is_empty() {
            "未署名".to_string()
        } else {
            format!("@{}", clip(&job.request.author, 22))
        };
        let byline = match &job.state {
            State::Saved(s) if s.at > 0 => format!("{}  ·  {}", creator, naming::timestamp(s.at)),
            State::Waiting => {
                let pos = self
                    .queue
                    .jobs
                    .iter()
                    .filter(|j| matches!(j.state, State::Waiting))
                    .position(|j| j.id == id)
                    .unwrap_or(0);
                format!("{}  ·  等待队列第 {} 位", creator, pos + 1)
            }
            _ => format!("{}  ·  {}", creator, kind(job)),
        };
        let detail = match &job.state {
            State::Saved(s) if s.warning.is_some() => s.warning.clone().unwrap_or_default(),
            State::Running { rate, .. } if *rate > 0 => job
                .state
                .detail()
                .split(" · ")
                .take(4)
                .collect::<Vec<_>>()
                .join(" · "),
            _ => job.state.detail(),
        };
        let mut body = div()
            .v_flex()
            .w_full()
            .min_w_0()
            .h(px(136.))
            .overflow_hidden()
            .px_4()
            .py_2p5()
            .justify_between()
            .border_b_1()
            .border_color(tone(LINE))
            .child(
                row()
                    .gap_3()
                    .child(art(
                        job.thumbnail.as_ref(),
                        !job.request.images.is_empty(),
                        36.,
                        44.,
                    ))
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(label(job.title().to_owned()).truncate())
                            .child(meta(byline).truncate()),
                    )
                    .child(
                        row()
                            .gap_1()
                            .child(icon(glyph, color, 14.))
                            .child(meta(status).text_color(tone(color))),
                    ),
            );
        if let State::Running { fraction, .. } = &job.state {
            body = body.child(track(*fraction, ACTION));
        }
        body.child(
            meta(detail)
                .truncate()
                .text_color(tone(if matches!(color, ALERT | ERROR) {
                    color
                } else {
                    SUB
                })),
        )
        .child(self.commands(job, false, cx))
    }

    pub(super) fn job_details(&self, id: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let mut sheet = scroll("task-detail");
        let Some(job) = self.queue.job(id) else {
            return sheet.child(meta("这条记录已经移除。"));
        };
        let (glyph, color, status) = state_text(&job.state);
        let page = job.request.page();
        let mut info = stack()
            .child(
                row()
                    .child(icon(glyph, color, 18.))
                    .child(label(status).text_color(tone(color)))
                    .child(div().flex_1())
                    .child(meta(kind(job))),
            )
            .child(label(job.title().to_owned()).line_height(px(22.)))
            .when(!job.request.author.is_empty(), |d| {
                d.child(meta(format!("@{}", job.request.author)))
            })
            .child(meta(format!("作品 ID  {}", job.request.aweme_id)));
        if job.request.duration > 0 && job.request.images.is_empty() {
            info = info.child(meta(format!(
                "作品时长   {}",
                quality::clock(job.request.duration)
            )));
        }
        sheet = sheet.child(info).child(rule());
        let mut result = stack().child(section(Glyph::Activity, "任务状态"));
        if let State::Running { fraction, .. } = &job.state {
            result = result.child(track(*fraction, ACTION));
        }
        result = result.child(
            div()
                .text_color(tone(if matches!(color, ERROR | ALERT) {
                    color
                } else {
                    SUB
                }))
                .child(job.state.detail()),
        );
        if let State::Saved(file) = &job.state {
            if file.at > 0 {
                result = result.child(meta(format!("保存时间   {}", naming::timestamp(file.at))));
            }
            if file.bytes > 0 {
                result = result.child(meta(format!("文件大小   {} 字节", file.bytes)));
            }
        }
        if job.plan.export == Export::Work && job.request.images.is_empty() {
            let preference = job
                .plan
                .variant
                .as_ref()
                .map(|v| {
                    let mut parts = Vec::new();
                    if let (Some(w), Some(h)) = (v.width, v.height) {
                        parts.push(format!("{w}×{h}"));
                    }
                    if v.fps_milli > 0 {
                        parts.push(format!("{} fps", quality::fps(v.fps_milli as f64 / 1000.)));
                    }
                    if !v.codec.is_empty() {
                        parts.push(v.codec.clone());
                    }
                    if parts.is_empty() {
                        "指定来源".to_string()
                    } else {
                        parts.join(" · ")
                    }
                })
                .unwrap_or_else(|| job.plan.mode.label().into());
            result = result.child(meta(format!("下载偏好   {preference}")));
        }
        sheet = sheet.child(result).child(rule());
        let path = match &job.state {
            State::Saved(file) => &file.path,
            _ => &job.dir,
        };
        let path_text = path.display().to_string();
        let title = job.title().to_owned();
        sheet = sheet
            .child(
                stack()
                    .child(section(Glyph::FolderOpen, "保存位置"))
                    .child(
                        div()
                            .text_color(tone(SUB))
                            .child(path_text.replace('\\', "\\\u{200b}")),
                    )
                    .child(self.commands(job, true, cx)),
            )
            .child(rule())
            .child(
                stack()
                    .child(section(Glyph::Link2, "原作品"))
                    .child(meta(page))
                    .child(
                        row()
                            .flex_wrap()
                            .child(
                                Button::new("copy-caption")
                                    .ghost()
                                    .small()
                                    .icon(Glyph::FileText)
                                    .label("复制文案")
                                    .disabled(job.request.title.is_empty())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_text(title.clone(), cx)
                                    })),
                            )
                            .child(
                                Button::new("copy-path")
                                    .ghost()
                                    .small()
                                    .icon(Glyph::FolderCog)
                                    .label("复制路径")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_text(path_text.clone(), cx)
                                    })),
                            ),
                    ),
            );
        if !job.state.unfinished() {
            sheet = sheet.child(rule()).child(
                stack()
                    .child(
                        Button::new("remove-record")
                            .accessibility_id("remove-record")
                            .ghost()
                            .icon(Glyph::Trash)
                            .label(if self.confirm_clear {
                                "确认移除此记录"
                            } else {
                                "移除这条记录"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.confirm_clear {
                                    this.confirm_clear = false;
                                    this.remove_record(id, cx);
                                } else {
                                    this.confirm_clear = true;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(meta("仅移除这条记录，已保存的文件会保留。")),
            );
        }
        sheet
    }
    pub(super) fn downloads_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let hits = self.queue.visible(self.filter, &self.query);
        let empty = self.queue.jobs.is_empty();
        let summary = self.queue.summary();
        let running = summary.running + summary.waiting;
        let paused = summary.paused;
        let completed = self.queue.jobs.len() - running - paused;
        let mut parts = Vec::new();
        if summary.running > 0 {
            parts.push(format!("{} 下载", summary.running));
        }
        if summary.waiting > 0 {
            parts.push(format!("{} 等待", summary.waiting));
        }
        if paused > 0 {
            parts.push(format!("{paused} 暂停"));
        }
        let counts = parts.join(" · ");
        let total = hits.len();
        let filters = [Filter::All, Filter::Active, Filter::Saved, Filter::Failed];
        let failed = summary.failed;
        let tabs = row()
            .w_full()
            .gap_1()
            .children(filters.into_iter().enumerate().map(|(i, f)| {
                let caption = if f == Filter::Failed && failed > 0 {
                    format!("失败 {failed}")
                } else {
                    f.label().into()
                };
                Button::new(("filter", i))
                    .accessibility_id(format!("filter-{i}"))
                    .small()
                    .ghost()
                    .flex_1()
                    .label(caption)
                    .selected(f == self.filter)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_filter(f, cx)))
            }));
        let header = div()
            .v_flex()
            .px_3()
            .pt_3()
            .pb_2()
            .gap_2()
            .flex_shrink_0()
            .border_b_1()
            .border_color(tone(LINE))
            .child(
                Input::new(&self.search)
                    .cleanable(true)
                    .prefix(icon(Glyph::Search, MUTED, 15.))
                    .aria_label("搜索下载记录")
                    .accessibility_id("search-history"),
            )
            .child(tabs)
            .when(running + paused > 0, |d| {
                d.child(
                    row()
                        .gap_1()
                        .child(meta(counts).min_w_0().truncate().flex_1())
                        .when(running > 0, |d| {
                            d.child(
                                Button::new("pause-all")
                                    .small()
                                    .ghost()
                                    .label("全部暂停")
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.all_tasks(true, w, cx)),
                                    ),
                            )
                        })
                        .when(paused > 0, |d| {
                            d.child(
                                Button::new("resume-all")
                                    .small()
                                    .ghost()
                                    .label("全部继续")
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.all_tasks(false, w, cx)),
                                    ),
                            )
                        }),
                )
            });
        let empty_view =
            div()
                .id("empty-queue")
                .v_flex()
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .when(total == 0, |d| {
                    d.child(
                        div()
                            .v_flex()
                            .items_center()
                            .justify_center()
                            .px_5()
                            .py_8()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .justify_center()
                                    .items_center()
                                    .size(px(52.))
                                    .rounded(px(13.))
                                    .bg(tone(TINT))
                                    .child(icon(
                                        if empty {
                                            Glyph::CloudDownload
                                        } else {
                                            Glyph::Search
                                        },
                                        ACTION,
                                        26.,
                                    )),
                            )
                            .child(label(if empty {
                                "还没有下载任务"
                            } else {
                                "没有匹配的记录"
                            }))
                            .child(
                                meta(if empty {
                                    "在网页选好作品，按 Ctrl + D 保存。也可以从链接导入多个作品。"
                                } else {
                                    "换个关键词，或试试其他筛选条件。"
                                })
                                .text_center(),
                            )
                            .when(empty, |d| {
                                d.child(
                                    Button::new("empty-import")
                                        .label("从链接导入")
                                        .icon(Glyph::ListPlus)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle(Panel::Import, cx)
                                        })),
                                )
                            }),
                    )
                });
        let list = if total == 0 {
            empty_view.into_any_element()
        } else {
            uniform_list(
                ("history", self.filter as usize),
                total,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|index| {
                            hits.get(index)
                                .and_then(|&ix| this.queue.jobs.get(ix))
                                .map(|job| this.job_row(job, cx))
                                .unwrap_or_else(|| div().h(px(136.)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.history_scroll)
            .min_h_0()
            .flex_1()
            .w_full()
            .into_any_element()
        };
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(list)
            .child(rule())
            .child(
                row()
                    .px_3()
                    .h(px(48.))
                    .justify_between()
                    .when(total > 6 && !self.confirm_clear, |d| {
                        d.child(
                            action(("jump-top", 0), Glyph::ArrowUpToLine, "返回顶部").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.history_scroll
                                        .scroll_to_item_strict(0, ScrollStrategy::Top);
                                    cx.notify();
                                }),
                            ),
                        )
                    })
                    .child(meta(if self.confirm_clear {
                        "保留文件和未完成任务".to_string()
                    } else {
                        format!(
                            "{total} 条记录 · {}",
                            if self.options.history {
                                "本地保存"
                            } else {
                                "仅本次"
                            }
                        )
                    }))
                    .child(
                        Button::new("clear")
                            .ghost()
                            .small()
                            .accessibility_id("clear-history")
                            .disabled(completed == 0 || self.busy() || self.batch.is_some())
                            .label(if self.confirm_clear {
                                "确认清除全部"
                            } else {
                                "清除记录"
                            })
                            .tooltip("清除所有已结束记录，不删除作品")
                            .on_click(cx.listener(|this, _, _, cx| this.clear_finished(cx))),
                    ),
            )
    }
}

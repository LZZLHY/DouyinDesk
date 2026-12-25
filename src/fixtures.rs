//! Developer-only offline render fixtures. Compiled out of the default EXE.
use super::*;
use quality::Candidate;
pub fn request() -> DownloadRequest {
    let mut data = DownloadRequest {
        aweme_id: "900001".into(),
        title: "海岸小记 · 等一场傍晚的落日".into(),
        author: "影像练习室".into(),
        duration: 36_000,
        ..Default::default()
    };
    for (w, h, fps, codec, bitrate, size) in [
        (1080, 1920, 60., "hevc", 8_400_000, 37_800_000),
        (1080, 1920, 30., "avc", 6_200_000, 27_900_000),
        (720, 1280, 30., "avc", 3_000_000, 13_500_000),
        (540, 960, 30., "avc", 1_200_000, 5_400_000),
    ] {
        data.candidates.push(Candidate {
            width: Some(w),
            height: Some(h),
            fps: Some(fps),
            codec: Some(codec.into()),
            bitrate: Some(bitrate),
            size: Some(size),
            ..Default::default()
        });
    }
    data
}

pub fn populate(mut app: AppView, window: &mut Window, cx: &mut Context<AppView>) -> AppView {
    let mode = std::env::var("DOUYIN_DESK_FIXTURE").unwrap_or_default();
    if web_mode() {
        if mode == "web-fault" || mode == "web-gpu" {
            let tx = app.tx.clone();
            let instance = app.browser_instance;
            let fault = if mode == "web-fault" {
                desktop::BrowserFault::Renderer
            } else {
                desktop::BrowserFault::Gpu
            };
            cx.spawn(async move |_, _| {
                smol::Timer::after(Duration::from_millis(1050)).await;
                let _ = tx.send(AppEvent::BrowserFault(instance, fault)).await;
            })
            .detach();
        }
        if mode == "web-txt" {
            app.panel = Some(Panel::Import);
            let path = app.data.join("local-fixture.txt");
            std::fs::write(&path,"https://www.douyin.com/video/900001\nhttps://www.douyin.com/note/900002\nhttps://example.invalid/\nhttps://www.douyin.com/video/900001").unwrap();
            app.drop_links(&[path], window, cx);
        }
        if mode == "web-many" || mode == "web-rate" {
            app.panel = Some(Panel::Import);
            let addresses = (1..=16)
                .map(|n| format!("https://www.douyin.com/video/{}", 920000 + n))
                .collect::<Vec<_>>()
                .join("\n");
            app.links
                .update(cx, |s, cx| s.set_value(addresses, window, cx));
        }
        if mode == "web-batch" {
            app.panel = Some(Panel::Import);
            app.links.update(cx,|s,cx|s.set_value("https://www.douyin.com/video/900001\nhttps://www.douyin.com/note/900002\nhttps://www.douyin.com/video/900003\nhttps://www.douyin.com/video/900001",window,cx));
        }
        if mode != "web-txt" {
            app.review_input(cx);
        }
        return app;
    }
    if !fixture_mode() {
        return app;
    }
    app.writer = None;
    app.queue = Queue::default();
    app.loading = false;
    app.status = "已识别当前作品".into();
    app.warning = false;
    let r = request();
    app.current = r.page();
    app.sync_address(window, cx);
    app.preview = Some(Preview {
        aweme_id: r.aweme_id.clone(),
        title: r.title.clone(),
        author: r.author.clone(),
        duration: r.duration,
        variants: r.candidates.clone(),
        ..Default::default()
    });
    app.refresh_choice();
    app.panel = match mode.as_str() {
        "quality" => {
            app.chosen = Some(r);
            Some(Panel::Quality)
        }
        "about" => Some(Panel::About),
        "settings" => Some(Panel::Settings),
        "import" => Some(Panel::Import),
        "empty" => Some(Panel::Downloads),
        "jobs" | "duplicate" | "waiting" => {
            let dir = app.dir.clone().unwrap_or_else(|| app.data.clone());
            let mut works = vec![
                (
                    "城市光影 / 夜晚的十字路口",
                    "行走日记",
                    State::Paused("已暂停 · 可断点续传".into()),
                ),
                (
                    "把一整个晴天装进镜头里",
                    "北岛",
                    State::Failed(network::Problem::new(
                        network::Kind::Expired,
                        "资源已失效，请重新识别作品",
                    )),
                ),
                (
                    "海岸小记 · 等一场傍晚的落日",
                    "影像练习室",
                    State::Saved(download::Saved {
                        path: dir.join("海岸小记 [900001].mp4"),
                        quality: "1080×1920 · 60 fps · HEVC · AAC · 37.8 MB".into(),
                        bytes: 37800000,
                        at: library::now(),
                        warning: None,
                    }),
                ),
                (
                    "山间徒步随拍｜穿过长长的森林，走到山顶再看看天空",
                    "野外札记",
                    State::Running {
                        signal: Arc::default(),
                        detail: "62% · 31.0 MB / 50.0 MB · 4.8 MB/s · 剩余 00:04".into(),
                        fraction: Some(0.62),
                        rate: 4_800_000,
                    },
                ),
            ];
            if mode == "waiting" {
                works.clear();
                works.push((
                    "正在处理的作品",
                    "本地验证",
                    State::Running {
                        signal: Arc::default(),
                        detail: "未报告长度".into(),
                        fraction: None,
                        rate: 0,
                    },
                ));
                works.push(("等待 1", "本地验证", State::Waiting));
                works.push(("等待 2", "本地验证", State::Waiting));
            }
            if mode == "duplicate" {
                works.retain(|(_, _, s)| matches!(s, State::Saved(_)));
            }
            for (index, (title, author, state)) in works.into_iter().enumerate() {
                let mut item = request();
                if !matches!(state, State::Saved(_)) {
                    item.aweme_id = (910001 + index).to_string();
                }
                item.title = title.into();
                item.author = author.into();
                let id = app
                    .queue
                    .add(item, dir.clone(), Plan::new(&app.options), None, &app.data)
                    .unwrap();
                app.queue.job_mut(id).unwrap().state = state;
            }
            if mode == "duplicate" {
                app.duplicate = Some(Pending {
                    request: r,
                    plan: Plan::new(&app.options),
                    retry: None,
                });
                Some(Panel::Quality)
            } else {
                Some(Panel::Downloads)
            }
        }
        _ => None,
    };
    app
}

pub fn web_mode() -> bool {
    std::env::var("DOUYIN_DESK_FIXTURE").is_ok_and(|s| s.starts_with("web-"))
        && std::env::var_os("DOUYIN_DESK_DATA_DIR").is_some_and(|s| !s.is_empty())
        && std::env::var_os("DOUYIN_DESK_DOWNLOAD_DIR").is_some_and(|s| !s.is_empty())
}

const RECOMMEND: &[u8] = include_bytes!("../tests/fixtures/recommend.bin");

fn sample_work(id: &str, mode: &str) -> serde_json::Value {
    use serde_json::json;
    if id == "900004" || (id == "900003" && mode.starts_with("web-recommend")) {
        let current = id == "900004";
        return json!({
            "aweme_id":id,
            "desc":if current { "离线样片 · 推荐页当前作品" } else { "不应下载的预加载作品" },
            "author":{"nickname":"本地验证"},
            "video":{"duration":303000, "width":320, "height":180, "fps":1, "has_audio":false,
                "play_addr":{"data_size":RECOMMEND.len(), "url_list":[if current {
                    "https://v.douyinvod.com/recommend.bin"
                } else { "https://v.douyinvod.com/preload.bin" }]}}
        });
    }
    let mut work = json!({
        "aweme_id":id,"desc":format!("离线样片 {id}"),"author":{"nickname":"本地验证"},
        "create_time":1700000000u64,
        "video":{"duration":1000,"width":96,"height":160,"cover":{"url_list":["https://p.douyinpic.com/offline.png"]},
            "bit_rate":[{"format":"mp4","bit_rate":29280,"fps":25,"codec_type":"avc","has_audio":true,
                "play_addr":{"width":96,"height":160,"data_size":3660,"url_list":["https://v.douyinvod.com/offline.bin"]}}]}
    });
    if id == "900002" {
        let images = if mode == "web-gallery" {
            (1..=8)
                .map(|i| format!("https://p.douyinpic.com/gallery/{i}.png"))
                .collect()
        } else {
            vec![
                "https://p.douyinpic.com/offline.png".into(),
                "https://p.douyinpic.com/offline2.png".into(),
            ]
        };
        work["images"] = serde_json::Value::Array(
            images
                .into_iter()
                .map(|url| json!({"url_list":[url]}))
                .collect(),
        );
    }
    work
}

fn offline_response(mode: &str, url: &str) -> (&'static str, std::borrow::Cow<'static, [u8]>) {
    use serde_json::json;
    if url.ends_with("/offline/sample.mp4") {
        return ("video/mp4", RECOMMEND.into());
    }
    if url.ends_with("/?recommend=1") {
        return (
            "text/html",
            include_bytes!("../tests/fixtures/recommend.html")
                .as_slice()
                .into(),
        );
    }
    if url.ends_with("/aweme/v1/web/tab/feed/") {
        let mut feed = json!({"aweme_list":[sample_work("900003",mode)]});
        if mode == "web-recommend" {
            feed["aweme_list"]
                .as_array_mut()
                .unwrap()
                .push(sample_work("900004", mode));
        } else if mode == "web-recommend-props" {
            feed["card"] = sample_work("900004", mode);
        }
        return ("application/json", feed.to_string().into_bytes().into());
    }
    if url.contains("/aweme/v1/web/aweme/detail/") {
        let id = url
            .split_once("?id=")
            .map(|(_, id)| id)
            .filter(|s| crate::navigation::valid_id(s))
            .unwrap_or("900001");
        let data = json!({"aweme_detail":sample_work(id,mode)});
        return ("application/json", data.to_string().into_bytes().into());
    }
    if mode == "web-recommend-conflict" {
        return ("text/html", r#"<video width="600" height="500" data-e2e-vid="900003"></video><script>fetch('/aweme/v1/web/aweme/detail/?id=900004')</script>"#.as_bytes().into());
    }
    let html = r#"<!doctype html><meta charset="utf-8"><style>body{background:#101319;color:#c6d1e4;font:16px "Microsoft YaHei UI";display:grid;place-items:center;height:92vh}main{text-align:center}small{color:#8292ae}p{margin:8px}</style><main><small>DouyinDesk · WebView2</small><p>本地模拟作品页</p><small id="result">加载中</small></main><script>const id=location.pathname.split('/').pop();fetch('/aweme/v1/web/aweme/detail/?id='+id).then(r=>r.json()).then(r=>document.querySelector('#result').textContent=r.aweme_detail.desc)</script>"#;
    ("text/html", html.as_bytes().into())
}

// The isolated QA executable serves all WebView2 responses in memory. It
// exercises the real HTTPS origin checks, preload script, IPC and native UI.
// No fixture route exists in a normal build.
pub fn offline_page(view: &wry::WebView) -> windows::core::Result<()> {
    use webview2_com::{
        take_pwstr, Microsoft::Web::WebView2::Win32::COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        WebResourceRequestedEventHandler,
    };
    use windows::{
        core::{w, HSTRING, PWSTR},
        Win32::UI::Shell::SHCreateMemStream,
    };
    use wry::WebViewExtWindows;
    let mode = std::env::var("DOUYIN_DESK_FIXTURE").unwrap_or_default();
    let page = if mode.starts_with("web-recommend") {
        "https://www.douyin.com/?recommend=1"
    } else if mode == "web-photos" || mode == "web-gallery" {
        "https://www.douyin.com/note/900002"
    } else {
        "https://www.douyin.com/video/900001"
    };
    let env = view.environment();
    // SAFETY: registration and callbacks are confined to the WebView UI thread.
    unsafe {
        let web = view.controller().CoreWebView2()?;
        web.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        let mut token = 0;
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let request = args.Request()?;
                let mut raw = PWSTR::null();
                request.Uri(&mut raw)?;
                let url = take_pwstr(raw);
                let (mime, body) = offline_response(&mode, &url);
                let stream = SHCreateMemStream(Some(body.as_ref()));
                let response = env.CreateWebResourceResponse(
                    stream.as_ref(),
                    200,
                    w!("OK"),
                    &HSTRING::from(format!("Content-Type: {mime}\r\nCache-Control: no-store")),
                )?;
                args.SetResponse(&response)
            })),
            &mut token,
        )?;
        web.Navigate(&HSTRING::from(page))?;
    }
    Ok(())
}
pub fn media(value: &str, start: Option<u64>) -> network::Result<network::Incoming> {
    use std::io::Cursor;
    let (bytes, mime): (&[u8], &str) = match value {
        _ if value.starts_with("https://p.douyinpic.com/gallery/") => {
            use std::io::Write;
            if let Some(dir) = std::env::var_os("DOUYIN_DESK_DATA_DIR") {
                if let Ok(mut log) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(PathBuf::from(dir).join("pictures.log"))
                {
                    let _ = writeln!(log, "{}", value.rsplit('/').next().unwrap_or_default());
                }
            }
            std::thread::sleep(Duration::from_millis(475));
            (include_bytes!("../assets/icon.png"), "image/png")
        }
        "https://v.douyinvod.com/recommend.bin" => (RECOMMEND, "video/mp4"),
        "https://v.douyinvod.com/offline.bin" => {
            (include_bytes!("../tests/fixtures/av.bin"), "video/mp4")
        }
        "https://p.douyinpic.com/offline.png" | "https://p.douyinpic.com/offline2.png" => {
            (include_bytes!("../assets/icon.png"), "image/png")
        }
        _ => return Err(network::Problem::invalid("测试构建仅使用本地样片")),
    };
    let test = std::env::var("DOUYIN_DESK_FIXTURE").unwrap_or_default();
    if mime == "video/mp4" && test == "web-expired" {
        static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return Err(network::Problem::new(
                network::Kind::Expired,
                "本地模拟地址已失效",
            ));
        }
    }
    if mime == "video/mp4" && test == "web-rate" {
        return Err(network::Problem::new(
            network::Kind::Limited,
            "测试服务要求稍后再试",
        ));
    }
    if mime == "video/mp4" && test == "web-many" {
        std::thread::sleep(Duration::from_millis(620));
    }
    let offset = start.unwrap_or_default() as usize;
    let remaining = bytes
        .get(offset..)
        .ok_or_else(|| network::Problem::invalid("测试断点无效"))?;
    let slow = mime == "video/mp4" && test == "web-slow";
    if slow {
        use std::io::Write;
        if let Some(dir) = std::env::var_os("DOUYIN_DESK_DATA_DIR") {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(PathBuf::from(dir).join("range-fixture.log"))
            {
                let _ = writeln!(f, "offset={offset}");
            }
        }
    }
    let data = Cursor::new(remaining.to_vec());
    let reader: Box<dyn std::io::Read + Send> = if slow && offset == 0 {
        Box::new(Slow(data))
    } else {
        Box::new(data)
    };
    Ok(network::Incoming {
        url: value.into(),
        status: if start.is_some() { 206 } else { 200 },
        mime: mime.into(),
        length: Some(remaining.len() as u64),
        tag: Some("\"offline-v1\"".to_owned()),
        range: start.map(|n| format!("bytes {n}-{}/{}", bytes.len() - 1, bytes.len())),
        reader,
    })
}

struct Slow(std::io::Cursor<Vec<u8>>);
impl std::io::Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(std::time::Duration::from_millis(150));
        let len = buf.len().min(96);
        self.0.read(&mut buf[..len])
    }
}

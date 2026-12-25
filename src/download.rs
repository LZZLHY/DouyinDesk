use crate::{navigation::host_is, AppEvent, Candidate, DownloadRequest};
use smol::channel::Sender;
use std::{
    collections::HashSet,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use url::Url;

const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0";
const REFERER: &str = "https://www.douyin.com/";
const MAX_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub quality: String,
}

struct Worker {
    id: usize,
    cancel: Arc<AtomicBool>,
    tx: Sender<AppEvent>,
}

pub fn run(
    id: usize,
    request: DownloadRequest,
    dir: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: Sender<AppEvent>,
) {
    let worker = Worker { id, cancel, tx };
    let result = worker.download_best(&request, &dir);
    let _ = worker.tx.send_blocking(AppEvent::Finished { id, result });
}

fn ordered_candidates(candidates: &[Candidate]) -> Vec<&Candidate> {
    let mut ranked: Vec<_> = candidates
        .iter()
        .filter(|c| !is_dash(c) && c.urls.iter().any(|url| is_allowed_url(url)))
        .collect();
    ranked.sort_by(|a, b| {
        pixels(b)
            .cmp(&pixels(a))
            .then_with(|| b.bitrate.cmp(&a.bitrate))
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| codec_rank(b).cmp(&codec_rank(a)))
    });
    ranked
}

impl Worker {
    fn check_cancelled(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            Err("已取消".into())
        } else {
            Ok(())
        }
    }

    fn download_best(&self, request: &DownloadRequest, dir: &Path) -> Result<Saved, String> {
        let candidates = ordered_candidates(&request.candidates);
        if candidates.is_empty() && request.candidates.iter().all(is_dash) {
            return Err("没有可用的完整 MP4，已跳过纯视频流".into());
        }
        let mut seen = HashSet::new();
        let mut error = String::from("没有可用的视频地址");
        for candidate in candidates {
            for url in &candidate.urls {
                self.check_cancelled()?;
                if !is_allowed_url(url) || !seen.insert(url) {
                    continue;
                }
                let response = match self.fetch(url) {
                    Ok(response) => response,
                    Err(err) => {
                        error = err;
                        continue;
                    }
                };
                let mut part = crate::settings::part_file(dir).map_err(|e| {
                    format!("创建下载文件失败 · {}", crate::settings::describe_error(&e))
                })?;
                let quality = quality_label(candidate);
                match self.stream(response, &mut part, &quality) {
                    Err(TransferError::Remote(err)) => {
                        error = err;
                        continue;
                    }
                    Err(TransferError::Local(err)) => return Err(err),
                    Ok(()) => {}
                }
                self.check_cancelled()?;
                let path = publish(part, dir, &file_stem(request)).map_err(|e| {
                    format!("保存文件失败 · {}", crate::settings::describe_error(&e))
                })?;
                return Ok(Saved { path, quality });
            }
        }
        Err(error)
    }

    fn fetch(&self, value: &str) -> Result<ureq::Response, String> {
        // Share the TLS session pool, but validate every redirect before connecting.
        static CLIENT: OnceLock<ureq::Agent> = OnceLock::new();
        let agent = CLIENT.get_or_init(|| {
            ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(20))
                .timeout_write(Duration::from_secs(20))
                .build()
        });
        let mut url = Url::parse(value).map_err(|_| "视频地址无效")?;
        for _ in 0..=5 {
            self.check_cancelled()?;
            if !is_allowed_url(url.as_str()) {
                return Err("视频来源不受支持".into());
            }
            let response = match agent
                .get(url.as_str())
                .set("Referer", REFERER)
                .set("User-Agent", USER_AGENT)
                .set("Accept", "video/mp4, application/octet-stream, */*")
                .set("Accept-Encoding", "identity")
                .call()
            {
                Ok(r) => r,
                Err(ureq::Error::Status(code, _)) => {
                    return Err(format!("HTTP {code}，请刷新视频后重试"))
                }
                Err(_) => return Err("无法连接视频服务器，请检查网络".into()),
            };
            match response.status() {
                200 => return Ok(response),
                301 | 302 | 303 | 307 | 308 => {
                    url = response
                        .header("location")
                        .and_then(|next| url.join(next).ok())
                        .ok_or("视频重定向无效")?;
                }
                code => return Err(format!("服务器未返回完整文件（HTTP {code}）")),
            }
        }
        Err("视频重定向次数过多".into())
    }

    fn stream(
        &self,
        response: ureq::Response,
        file: &mut NamedTempFile,
        quality: &str,
    ) -> Result<(), TransferError> {
        use TransferError::{Local, Remote};
        let kind = response.content_type().to_ascii_lowercase();
        if !(kind.starts_with("video/")
            || kind == "application/octet-stream"
            || kind == "application/mp4")
        {
            return Err(Remote("返回内容不是视频，请刷新后重试".into()));
        }
        let total = response
            .header("content-length")
            .and_then(|v| v.parse::<u64>().ok());
        if total.is_some_and(|n| n > MAX_TOTAL_BYTES) {
            return Err(Remote("视频超过 8 GB 限制".into()));
        }
        let mut reader = response.into_reader();
        let mut buffer = vec![0; 128 * 1024];
        let mut bytes = 0u64;
        let start = Instant::now();
        let mut last = start;
        // read_exact tolerates a header split across many network packets.
        reader
            .read_exact(&mut buffer[..12])
            .map_err(|_| Remote("视频文件头不完整".into()))?;
        if &buffer[4..8] != b"ftyp" {
            return Err(Remote("未收到有效的 MP4 文件".into()));
        }
        let mut n = 12;
        loop {
            self.check_cancelled().map_err(Local)?;
            bytes += n as u64;
            if bytes > MAX_TOTAL_BYTES {
                return Err(Remote("视频超过 8 GB 限制".into()));
            }
            file.write_all(&buffer[..n])
                .map_err(|e| Local(format!("写入失败（{e}）")))?;
            if last.elapsed() >= Duration::from_millis(250) {
                let (detail, fraction) =
                    progress(quality, bytes, total, start.elapsed().as_secs_f64());
                let _ = self.tx.send_blocking(AppEvent::Progress {
                    id: self.id,
                    detail,
                    fraction,
                });
                last = Instant::now();
            }
            n = reader
                .read(&mut buffer)
                .map_err(|_| Remote("网络中断，下载不完整".into()))?;
            if n == 0 {
                break;
            }
        }
        if total.is_some_and(|n| n != bytes) {
            return Err(Remote("文件长度与服务器声明不符".into()));
        }
        file.flush()
            .map_err(|e| Local(format!("写入失败（{e}）")))?;
        Ok(())
    }
}

enum TransferError {
    Local(String),
    Remote(String),
}

fn progress(
    quality: &str,
    downloaded: u64,
    total: Option<u64>,
    elapsed: f64,
) -> (String, Option<f32>) {
    let mb = downloaded as f64 / 1_000_000.;
    let fraction = total
        .filter(|n| *n != 0)
        .map(|n| (downloaded as f32 / n as f32).min(1.));
    let size = match fraction {
        Some(p) => format!(
            "{:.0}%  ·  {:.1} / {:.1} MB",
            p * 100.,
            mb,
            total.unwrap() as f64 / 1_000_000.
        ),
        None => format!("{mb:.1} MB"),
    };
    let speed = mb / elapsed.max(0.001);
    (
        format!("{size}  ·  {speed:.1} MB/s  ·  {quality}"),
        fraction,
    )
}

/// Check the same create / write / no-clobber rename / cleanup sequence as a
/// download. The random basename is owned by us, never a fixed user filename.
pub fn check_save_path(dir: &Path) -> io::Result<()> {
    crate::settings::check_directory(dir)?;
    let mut part = crate::settings::part_file(dir)?;
    part.write_all(b"DouyinDesk save check")?;
    part.flush()?;
    let path = part.path().with_extension("mp4");
    // Retain ownership of this exact file through the rename. A collision
    // leaves the existing file alone and drops only our own .part.
    let file = part.persist_noclobber(&path).map_err(|error| error.error)?;
    NamedTempFile::from_parts(file, tempfile::TempPath::try_from_path(path)?).close()
}

fn publish(mut part: NamedTempFile, dir: &Path, stem: &str) -> io::Result<PathBuf> {
    // Atomic no-clobber promotion also protects against another app instance.
    for index in 1..=100_000 {
        let suffix = if index == 1 {
            String::new()
        } else {
            format!(" ({index})")
        };
        let path = dir.join(format!("{stem}{suffix}.mp4"));
        match part.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => part = e.file,
            Err(e) => return Err(e.error),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "同名文件过多"))
}

fn is_allowed_url(value: &str) -> bool {
    if value.len() > 4096 {
        return false;
    }
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && [
            "douyin.com",
            "douyinvod.com",
            "douyincdn.com",
            "bytecdn.cn",
            "snssdk.com",
            "amemv.com",
            "pstatp.com",
        ]
        .iter()
        .any(|domain| host_is(host, domain))
}

fn pixels(candidate: &Candidate) -> u64 {
    candidate.width.unwrap_or(0) as u64 * candidate.height.unwrap_or(0) as u64
}

fn codec_rank(candidate: &Candidate) -> u8 {
    match candidate
        .codec
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("avc") | Some("h264") => 2,
        Some("hevc") | Some("h265") => 1,
        _ => 0,
    }
}

fn is_dash(candidate: &Candidate) -> bool {
    candidate
        .format
        .as_deref()
        .is_some_and(|format| format.eq_ignore_ascii_case("dash"))
        || candidate.urls.iter().any(|url| url.contains("/play/dash"))
}

fn quality_label(candidate: &Candidate) -> String {
    let mut parts = Vec::new();
    if let (Some(width), Some(height)) = (candidate.width, candidate.height) {
        parts.push(format!("{width}×{height}"));
    }
    if let Some(codec) = candidate.codec.as_deref() {
        let codec_lower = codec.to_ascii_lowercase();
        let codec_display = match codec_lower.as_str() {
            "hevc" | "h265" => "HEVC",
            "avc" | "h264" => "H.264",
            other => other,
        };
        parts.push(codec_display.to_string());
    }
    if let Some(bitrate) = candidate.bitrate {
        parts.push(format!("{:.1} Mbps", bitrate as f64 / 1_000_000.0));
    }
    if parts.is_empty() {
        if let Some(label) = &candidate.label {
            parts.push(label.clone());
        }
    }
    parts.join(" ")
}

fn file_stem(request: &DownloadRequest) -> String {
    let author = sanitize_component(&request.author, 24);
    let title = sanitize_component(&request.title, 64);
    let id = sanitize_component(&request.aweme_id, 32);

    let mut stem = String::new();
    if !author.is_empty() {
        stem.push_str(&author);
        stem.push_str(" - ");
    }
    if title.is_empty() {
        stem.push_str("抖音视频");
    } else {
        stem.push_str(&title);
    }
    if !id.is_empty() {
        stem.push_str(" [");
        stem.push_str(&id);
        stem.push(']');
    }
    stem.chars().take(120).collect()
}

fn sanitize_component(value: &str, max_chars: usize) -> String {
    let mut result = String::new();
    for character in value.chars().take(max_chars) {
        let character = match character {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            '\n' | '\r' | '\t' => ' ',
            character if character.is_control() => ' ',
            character => character,
        };
        result.push(character);
    }
    result
        .trim()
        .trim_end_matches(['.', ' '])
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(format: &str, width: u32, rate: u64) -> Candidate {
        Candidate {
            urls: vec!["https://v1.douyinvod.com/media".into()],
            width: Some(width),
            height: Some(720),
            bitrate: Some(rate),
            format: Some(format.into()),
            ..Default::default()
        }
    }

    #[test]
    fn release_directory_check_leaves_user_files_untouched() {
        let dir = crate::test_dir();
        let video = dir.path().join("DouyinDesk-example.mp4");
        std::fs::write(&video, "retained").unwrap();
        check_save_path(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(video).unwrap(), "retained");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        let missing = dir.path().join("missing");
        assert!(check_save_path(&missing).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn always_rejects_dash_and_orders_by_resolution_then_bitrate() {
        let list = [
            candidate("dash", 4000, 8000),
            candidate("mp4", 1080, 4000),
            candidate("mp4", 1920, 1000),
            candidate("mp4", 1920, 2000),
        ];
        assert!(ordered_candidates(&list[..1]).is_empty());
        let filtered = ordered_candidates(&list);
        assert_eq!(filtered.len(), 3);
        assert_eq!(filtered[0].bitrate, Some(2000));
        assert_eq!(filtered[1].width, Some(1920));
    }

    #[test]
    fn media_source_is_checked_including_redirect_targets() {
        for url in [
            "https://evil.test/a",
            "http://douyin.com/a",
            "https://fake-douyin.com/",
            "https://u@douyin.com/",
            "https://douyinvod.com:444/",
        ] {
            assert!(!is_allowed_url(url));
        }
        assert!(is_allowed_url("https://v3.douyinvod.com/a"));
    }

    #[test]
    fn save_never_overwrites_and_failed_files_are_removed() {
        let dir = crate::test_dir();
        let (tx, _rx) = smol::channel::unbounded();
        let worker = Worker {
            id: 1,
            cancel: Default::default(),
            tx,
        };
        let response = |body: &'static str, expected: usize| {
            format!("HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {expected}\r\n\r\n{body}")
                .parse::<ureq::Response>().unwrap()
        };
        for (body, expected) in [("html", 4), ("1234xxxx5678", 12), ("1234ftypabcd", 16)] {
            let mut part = crate::settings::part_file(dir.path()).unwrap();
            assert!(worker
                .stream(response(body, expected), &mut part, "")
                .is_err());
        }
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        std::fs::write(dir.path().join("test.mp4"), b"old").unwrap();
        let mut part = crate::settings::part_file(dir.path()).unwrap();
        let body = "1234ftypisom12345678";
        assert!(worker
            .stream(response(body, body.len()), &mut part, "")
            .is_ok());
        let path = publish(part, dir.path(), "test").unwrap();
        assert_eq!(path, dir.path().join("test (2).mp4"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), body);
        assert_eq!(std::fs::read(dir.path().join("test.mp4")).unwrap(), b"old");
    }

    #[test]
    fn cancellation_and_unknown_content_length() {
        let (tx, _rx) = smol::channel::unbounded();
        let worker = Worker {
            id: 1,
            cancel: Arc::new(AtomicBool::new(true)),
            tx,
        };
        assert!(worker.check_cancelled().is_err());
        assert_eq!(progress("", 100, None, 1.).1, None);
        assert_eq!(progress("", 100, Some(400), 1.).1, Some(0.25));
        assert_eq!(sanitize_component("a:/b?  .", 50), "a__b_");
    }
}

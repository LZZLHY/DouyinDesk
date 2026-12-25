use crate::{
    artwork,
    library::{self, Plan},
    media::{self, Media},
    naming,
    network::{self, Incoming, Kind, Problem, Result, Signal},
    quality::{self, Candidate, DownloadRequest, Export, Variant},
    resume::{Partial, Representation},
    settings, AppEvent,
};
use smol::channel::Sender;
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use windows::{core::HSTRING, Win32::Storage::FileSystem::GetDiskFreeSpaceExW};

pub const MAX_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;
#[derive(Debug, Clone)]
pub struct Saved {
    pub path: PathBuf,
    pub quality: String,
    pub bytes: u64,
    pub at: u64,
    pub warning: Option<String>,
}
impl Saved {
    fn new(path: PathBuf, quality: String, bytes: u64) -> Self {
        Self {
            path,
            quality,
            bytes,
            at: library::now(),
            warning: None,
        }
    }
}

pub struct Task {
    pub request: Arc<DownloadRequest>,
    pub plan: Plan,
    pub dir: PathBuf,
    pub data: PathBuf,
    pub key: String,
}
pub struct Worker {
    pub id: usize,
    pub signal: Arc<Signal>,
    pub tx: Sender<AppEvent>,
}
impl Worker {
    pub fn run(&self, task: Task) {
        let result = self.download(&task);
        drop(task);
        let _ = self.tx.send_blocking(AppEvent::Finished {
            id: self.id,
            result,
        });
    }
    fn status(&self, detail: impl Into<String>, fraction: Option<f32>) {
        // Drop an obsolete paint update rather than blocking a network thread.
        let _ = self.tx.try_send(AppEvent::Progress {
            id: self.id,
            detail: detail.into(),
            fraction,
            rate: 0,
        });
    }
    fn download(&self, task: &Task) -> Result<Saved> {
        self.signal.check()?;
        let r = &*task.request;
        let dir = naming::directory(&task.dir, r, task.plan.by_author).map_err(Problem::local)?;
        let stem = naming::stem(&dir, r, &task.plan.template, None);
        match task.plan.export {
            Export::Text | Export::Json => export_info(r, &dir, &stem, task.plan.export),
            Export::Cover => self.cover(r, &dir, &stem, task.plan.limit),
            Export::Work if !r.images.is_empty() => self.gallery(task, &dir, &stem),
            Export::Work => self.video(task, &dir, network::fetch),
        }
    }
    fn cover(&self, r: &DownloadRequest, dir: &Path, stem: &str, limit: u32) -> Result<Saved> {
        self.status("正在保存封面…", None);
        let pic = artwork::picture(&r.cover, &self.signal, false, limit)?;
        self.signal.check()?;
        let path = write_new(dir, &format!("{stem} - 封面"), pic.ext, &pic.data)?;
        Ok(Saved::new(
            path,
            format!("封面 · {}", quality::size(pic.data.len() as u64)),
            pic.data.len() as u64,
        ))
    }
    fn gallery(&self, task: &Task, dir: &Path, stem: &str) -> Result<Saved> {
        let r = &*task.request;
        let count = r.images.len();
        let mut album = crate::album::Album::open(&task.data, &task.key, dir, task.plan.resume, r);
        let mut fill = || -> Result<_> {
            for (i, urls) in r.images.iter().enumerate().skip(album.count()) {
                self.signal.check()?;
                self.status(
                    format!(
                        "正在保存图片 {}/{} · 已保存 {}",
                        i + 1,
                        count,
                        quality::size(album.bytes())
                    ),
                    Some(i as f32 / count as f32),
                );
                let pic = artwork::picture(urls, &self.signal, false, task.plan.limit)?;
                self.signal.check()?;
                album.push(pic)?;
            }
            self.signal.check()?;
            let work = tempfile::Builder::new()
                .prefix("DouyinDesk-album-")
                .tempdir_in(dir)
                .map_err(Problem::local)?;
            let extras = self.extras(task, work.path(), "作品");
            self.signal.check()?;
            Ok((work, extras))
        };
        let (work, extras) = match fill() {
            Ok(pair) => pair,
            Err(e) => return Err(album.interrupted(e, &self.signal)),
        };
        let total = album.bytes();
        album.assemble(work.path())?;
        self.signal.check()?;
        for i in 1..=10_000 {
            let path = dir.join(unique(stem, i));
            if path.try_exists().map_err(Problem::local)? {
                continue;
            }
            match fs::rename(work.path(), &path) {
                Ok(()) => {
                    let _ = work.keep();
                    let mut saved = Saved::new(
                        path,
                        format!("{count} 张图片 · {}", quality::size(total)),
                        total,
                    );
                    saved.warning = extras;
                    return Ok(saved);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(Problem::local(e)),
            }
        }
        Err(Problem::invalid("同名文件夹过多"))
    }
    fn extras(&self, task: &Task, dir: &Path, stem: &str) -> Option<String> {
        let mut failed = Vec::new();
        let r = &task.request;
        if task.plan.save_text && export_info(r, dir, stem, Export::Text).is_err() {
            failed.push("文案");
        }
        if task.plan.save_json && export_info(r, dir, stem, Export::Json).is_err() {
            failed.push("信息");
        }
        if task.plan.save_cover && self.cover(r, dir, stem, task.plan.limit).is_err() {
            failed.push("封面");
        }
        (!failed.is_empty()).then(|| format!("{}未保存", failed.join("、")))
    }

    fn publish_video(
        &self,
        task: &Task,
        dir: &Path,
        part: NamedTempFile,
        info: Media,
        reduced: bool,
    ) -> Result<Saved> {
        self.signal.check()?;
        let stem = naming::stem(dir, &task.request, &task.plan.template, Some(&info));
        let path = publish(part, dir, &stem, "mp4").map_err(Problem::local)?;
        let actual_stem = path.file_stem().and_then(|v| v.to_str()).unwrap_or(&stem);
        let extras = self.extras(task, dir, actual_stem);
        let mut saved = Saved::new(path, info.describe(), info.bytes);
        let mut warnings = Vec::new();
        if reduced {
            warnings.push("目标画质不可用，已降低画质".to_string());
        }
        if let Some(w) = extras {
            warnings.push(w);
        }
        if !warnings.is_empty() {
            saved.warning = Some(warnings.join(" · "));
        }
        Ok(saved)
    }

    fn video(
        &self,
        task: &Task,
        dir: &Path,
        mut fetch: impl FnMut(&str, Option<u64>, &Signal) -> Result<Incoming>,
    ) -> Result<Saved> {
        let r = &task.request;
        let plan = &task.plan;
        let mut ranked = quality::rank(&r.candidates, plan.mode, r.duration);
        let expect_audio = ranked.iter().any(|c| c.has_audio == Some(true));
        if let Some(wanted) = &plan.variant {
            ranked.retain(|c| c.variant() == *wanted);
        }
        let Some(best) = ranked.first() else {
            return Err(Problem::new(
                Kind::Expired,
                "目标画质暂不可用，请重新识别或选择其他画质",
            ));
        };
        let target = best.variant();
        let mut last_notice = None::<Instant>;
        let mut part = match Partial::open_with_progress(
            dir,
            &task.data,
            &task.key,
            plan.resume,
            |bytes, total| {
                if self.signal.check().is_err() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                if total > 2 * 1024 * 1024
                    && last_notice.is_none_or(|t| t.elapsed() >= Duration::from_millis(250))
                {
                    last_notice = Some(Instant::now());
                    self.status(
                        format!(
                            "正在检查断点 · {} / {}",
                            quality::size(bytes),
                            quality::size(total)
                        ),
                        None,
                    );
                }
                Ok(())
            },
        ) {
            Ok(part) => part,
            Err(e) => {
                if let Err(mut interrupt) = self.signal.check() {
                    if interrupt.kind == Kind::Cancelled {
                        crate::resume::discard(&task.data, &task.key, dir);
                    } else {
                        interrupt.checkpoint = true;
                        interrupt.message = "已暂停 · 断点将在继续时重新检查".into();
                    }
                    return Err(interrupt);
                }
                return Err(Problem::local(e));
            }
        };
        let mut seen = HashSet::new();
        let mut last = Problem::invalid("没有可用的完整 MP4");
        let mut lost = 0usize;
        let mut stale = false;
        let mut invalid = false;
        let mut dirty = false;
        // If the CDN labels a lower quality rendition as HD, keep the verified
        // file until we have checked the remaining higher-quality addresses.
        // Never publish two versions. Bound extra traffic and disk usage.
        let mut fallback: Option<(NamedTempFile, Media, Variant)> = None;
        let mut alternatives = 0;
        'variants: for candidate in ranked {
            if plan.strict && below(&candidate.variant(), &target) {
                continue;
            }
            if let Some((_, _, actual)) = &fallback {
                if !below(actual, &candidate.variant()) {
                    continue;
                }
            }
            for address in &candidate.urls {
                if !quality::allowed(address) || !seen.insert(address) {
                    continue;
                }
                if seen.len() > 24 {
                    break 'variants;
                }
                if let Some((_, _, actual)) = &fallback {
                    if !below(actual, &candidate.variant()) {
                        continue;
                    }
                    if alternatives >= 3 {
                        break 'variants;
                    }
                    alternatives += 1;
                }
                let mut attempt = 0usize;
                let mut reset = false;
                loop {
                    if let Err(e) = self.signal.check() {
                        last = e;
                        break 'variants;
                    }
                    let start = part.range().map(|r| r.0);
                    if start.is_some() {
                        self.status("正在验证续传位置…", None);
                    } else if seen.len() > 1 {
                        self.status(
                            if fallback.is_some() {
                                format!("正在核对更高画质 · {}", candidate.label())
                            } else {
                                format!("正在切换可用资源 · {}", candidate.label())
                            },
                            None,
                        );
                    }
                    let answer = fetch(address, start, &self.signal)
                        .and_then(|resp| self.stream(resp, &mut part, candidate, r.duration, plan));
                    match answer {
                        Ok(info) => {
                            if expect_audio && info.audio.is_none() {
                                last = Problem::invalid("该版本缺少作品音轨，已尝试其他来源");
                                invalid = true;
                                dirty = true;
                                part.reset(None).map_err(Problem::local)?;
                                break;
                            }
                            let actual = Variant {
                                width: Some(info.width),
                                height: Some(info.height),
                                fps_milli: (info.fps * 1000.).round() as u32,
                                codec: info.codec.clone(),
                                bitrate: None,
                            };
                            let reduced = below(&actual, &target);
                            let different = plan.variant.is_some()
                                && (!target.codec.is_empty() && actual.codec != target.codec
                                    || (target.width.is_some()
                                        && target.height.is_some()
                                        && (target.width != actual.width
                                            || target.height != actual.height)));
                            if ((plan.strict || plan.variant.is_some()) && reduced)
                                || different
                                || (plan.variant.is_some()
                                    && target.fps_milli != 0
                                    && actual.fps_milli.abs_diff(target.fps_milli) > 1000)
                            {
                                last = Problem::invalid("实际画质与所选规格不符，未保存低画质文件");
                                invalid = true;
                                dirty = true;
                                part.reset(None).map_err(Problem::local)?;
                                break;
                            }
                            if let Err(e) = self.signal.check() {
                                last = e;
                                break 'variants;
                            }
                            part.clear();
                            // A valid fallback may already be better than the
                            // newest response. Never discard it for a worse one.
                            if reduced
                                && plan.mode != quality::Mode::Small
                                && (fallback.is_some() || below(&actual, &candidate.variant()))
                            {
                                if fallback
                                    .as_ref()
                                    .is_none_or(|(_, _, prev)| below(prev, &actual))
                                {
                                    if let Ok(next) =
                                        Partial::new(dir, &task.data, &task.key, plan.resume)
                                    {
                                        let previous = std::mem::replace(&mut part, next);
                                        fallback = Some((previous.file, info, actual));
                                    } else {
                                        return self
                                            .publish_video(task, dir, part.file, info, true);
                                    }
                                } else {
                                    part.reset(None).map_err(Problem::local)?;
                                }
                                break;
                            }
                            return self.publish_video(task, dir, part.file, info, reduced);
                        }
                        Err(err) if err.kind == Kind::Range && !reset => {
                            part.reset(None).map_err(Problem::local)?;
                            reset = true;
                            self.status("资源已变更，正在重新下载…", None);
                            continue;
                        }
                        Err(err) if err.kind == Kind::Network => {
                            last = err;
                            lost += 1;
                            if lost >= 5 {
                                break 'variants;
                            }
                            if fallback.is_some() {
                                break;
                            }
                            if attempt >= 2 {
                                break;
                            }
                            attempt += 1;
                            self.status(format!("网络中断，正在重试 {attempt}/2"), None);
                            if let Err(e) = self
                                .signal
                                .wait(Duration::from_millis(350 * attempt as u64 * attempt as u64))
                            {
                                last = e;
                                break 'variants;
                            }
                        }
                        Err(err) => {
                            let stop = err.stop();
                            stale |= err.kind == Kind::Expired;
                            invalid |= err.kind == Kind::Invalid;
                            dirty = matches!(err.kind, Kind::Invalid | Kind::Range);
                            last = err;
                            if stop {
                                break 'variants;
                            }
                            if dirty {
                                part.reset(None).map_err(Problem::local)?;
                            }
                            break;
                        }
                    }
                }
            }
        }
        if let Err(e) = self.signal.check() {
            last = e;
        }
        if !matches!(last.kind, Kind::Cancelled | Kind::Paused) {
            if let Some((file, info, _)) = fallback {
                part.clear();
                drop(part);
                return self.publish_video(task, dir, file, info, true);
            }
        }
        if last.kind == Kind::Cancelled || (dirty && part.range().is_none()) {
            part.clear();
        } else if part.park() {
            last.checkpoint = true;
            last.message = if last.kind == Kind::Paused {
                "已暂停 · 可断点续传".into()
            } else {
                format!("{} · 已保留断点", last.message)
            };
        } else if last.kind == Kind::Paused {
            last.message = "已暂停 · 此资源继续时将从头下载".into();
        }
        if stale && !invalid && !last.stop() && last.kind != Kind::Expired {
            last.kind = Kind::Expired;
        }
        Err(last)
    }

    fn stream(
        &self,
        mut reply: Incoming,
        part: &mut Partial,
        candidate: &Candidate,
        duration: u64,
        plan: &Plan,
    ) -> Result<Media> {
        if !(reply.mime.starts_with("video/")
            || matches!(
                reply.mime.as_str(),
                "application/octet-stream" | "application/mp4"
            ))
        {
            return Err(if reply.mime.contains("html") {
                Problem::new(Kind::Expired, "请在原作品页面检查登录或完成验证")
            } else {
                Problem::invalid("返回的内容不是视频")
            });
        }
        let total = if reply.status == 206 {
            let err = || Problem::new(Kind::Range, "无法确认续传资源一致");
            let (offset, total) = part.range().ok_or_else(err)?;
            let expected = format!("bytes {offset}-{}/{total}", total - 1);
            let rep = Representation::from_headers(&reply.url, reply.tag.as_deref(), Some(total))
                .ok_or_else(err)?;
            if !part.matches(&rep)
                || reply.range.as_deref() != Some(expected.as_str())
                || reply.length != Some(total - offset)
            {
                return Err(err());
            }
            Some(total)
        } else if reply.status == 200 {
            if reply.range.is_some() {
                return Err(Problem::invalid("服务器返回了不完整的范围"));
            }
            if reply.length.is_some_and(|n| n > MAX_TOTAL_BYTES) {
                return Err(Problem::invalid("视频超过 8 GiB 限制"));
            }
            let rep = Representation::from_headers(&reply.url, reply.tag.as_deref(), reply.length);
            if part.bytes > 0 {
                self.status("服务器不支持续传，正在从头下载…", None);
            }
            part.reset(rep).map_err(Problem::local)?;
            reply.length
        } else {
            return Err(Problem::invalid("服务器没有返回完整媒体文件"));
        };
        if let (Some(n), Some(free)) = (
            total,
            free_space(part.file.path().parent().unwrap_or(Path::new(""))),
        ) {
            if n.saturating_sub(part.bytes) > free {
                return Err(Problem::new(
                    Kind::Local,
                    format!(
                        "空间不足 · 还需 {}，可用 {}",
                        quality::size(n - part.bytes),
                        quality::size(free)
                    ),
                ));
            }
        }
        let quality = candidate.label();
        let mut buffer = vec![0; 128 * 1024];
        let mut pending = 0usize;
        let mut flush_at = Instant::now();
        let mut meter = Meter::new(part.bytes);
        let baseline = part.bytes;
        let start = Instant::now();
        if part.bytes == 0 {
            reply
                .reader
                .read_exact(&mut buffer[..12])
                .map_err(|_| Problem::network())?;
            if &buffer[4..8] != b"ftyp" {
                return Err(Problem::invalid("未收到有效的 MP4 文件"));
            }
            part.write(&buffer[..12]).map_err(Problem::local)?;
        }
        loop {
            self.signal.check()?;
            let result = reply.reader.read(&mut buffer[pending..]);
            let read = result.as_ref().copied().unwrap_or(0);
            pending += read;
            if part.bytes + pending as u64 > MAX_TOTAL_BYTES
                || total.is_some_and(|n| part.bytes + pending as u64 > n)
            {
                return Err(Problem::invalid("文件长度超过声明值或 8 GiB 限制"));
            }
            // Coalesce small TLS records into sequential writes without
            // withholding progress on slow links or dropping a retry prefix.
            if read > 0 && pending < buffer.len() && flush_at.elapsed() < Duration::from_millis(130)
            {
                continue;
            }
            if pending != 0 {
                part.write(&buffer[..pending]).map_err(Problem::local)?;
                pending = 0;
                flush_at = Instant::now();
            }
            result.map_err(|_| Problem::network())?;
            if plan.limit > 0 {
                let budget = Duration::from_secs_f64(
                    (part.bytes - baseline) as f64 / (plan.limit as f64 * 1_000_000.),
                );
                if let Some(delay) = budget.checked_sub(start.elapsed()) {
                    self.signal.wait(delay)?;
                }
            }
            if read == 0 {
                break;
            }
            if let Some((detail, fraction)) = meter.tick(&quality, part.bytes, total) {
                let _ = self.tx.try_send(AppEvent::Progress {
                    id: self.id,
                    detail,
                    fraction,
                    rate: meter.rate.max(0.) as u64,
                });
            }
        }
        if total.is_some_and(|n| n != part.bytes) {
            return Err(Problem::network());
        }
        self.signal.check()?;
        self.status("正在核验画质与音视频轨道…", Some(1.));
        part.file.flush().map_err(Problem::local)?;
        let info = media::inspect(part.file.as_file_mut())
            .map_err(Problem::local)?
            .map_err(Problem::invalid)?;
        info.verify(duration, candidate.has_audio == Some(true))
            .map_err(Problem::invalid)?;
        Ok(info)
    }
}

fn pixels(c: &Variant) -> u64 {
    c.width.unwrap_or(0) as u64 * c.height.unwrap_or(0) as u64
}
fn below(c: &Variant, target: &Variant) -> bool {
    let actual = pixels(c);
    let best = pixels(target);
    (best > 0 && actual < best)
        || (best == actual
            && target.fps_milli > 0
            && c.fps_milli.saturating_add(1000) < target.fps_milli)
}
pub fn free_space(dir: &Path) -> Option<u64> {
    let mut bytes = 0;
    // SAFETY: the HSTRING and output pointer live for the entire API call.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(dir.as_os_str()),
            Some(&mut bytes),
            None,
            None,
        )
        .ok()?;
    }
    Some(bytes)
}

struct Meter {
    last: Instant,
    bytes: u64,
    rate: f64,
}
impl Meter {
    fn new(bytes: u64) -> Self {
        Self {
            last: Instant::now(),
            bytes,
            rate: 0.,
        }
    }
    fn tick(
        &mut self,
        quality: &str,
        bytes: u64,
        total: Option<u64>,
    ) -> Option<(String, Option<f32>)> {
        let elapsed = self.last.elapsed();
        if elapsed < Duration::from_millis(300) {
            return None;
        }
        let current = bytes.saturating_sub(self.bytes) as f64 / elapsed.as_secs_f64();
        self.rate = if self.rate == 0. {
            current
        } else {
            self.rate * 0.7 + current * 0.3
        };
        self.last = Instant::now();
        self.bytes = bytes;
        Some(progress(quality, bytes, total, self.rate))
    }
}
fn progress(quality: &str, bytes: u64, total: Option<u64>, rate: f64) -> (String, Option<f32>) {
    let fraction = total
        .filter(|n| *n > 0)
        .map(|n| (bytes as f32 / n as f32).min(1.));
    let size = quality::size(bytes);
    let amount = match (fraction, total) {
        (Some(f), Some(t)) => format!("{:.0}% · {size} / {}", f * 100., quality::size(t)),
        _ => size,
    };
    let mut text = format!("{amount} · {}/s", quality::size(rate.max(0.) as u64));
    if let Some(n) = total.filter(|t| rate > 0. && *t > bytes) {
        let secs = ((n - bytes) as f64 / rate).ceil() as u64;
        if secs > 0 && secs < 86400 {
            text.push_str(&format!(" · 剩余 {}", quality::clock(secs * 1000)));
        }
    }
    if !quality.is_empty() {
        text.push_str(&format!(" · {quality}"));
    }
    (text, fraction)
}

fn unique(stem: &str, index: u32) -> String {
    if index == 1 {
        stem.to_owned()
    } else {
        format!("{stem} ({index})")
    }
}

fn publish(mut part: NamedTempFile, dir: &Path, stem: &str, ext: &str) -> io::Result<PathBuf> {
    for i in 1..=100_000 {
        let path = dir.join(format!("{}.{ext}", unique(stem, i)));
        match part.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => part = e.file,
            Err(e) => return Err(e.error),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "同名文件过多"))
}

fn write_new(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    let mut temp = settings::part_file(dir).map_err(Problem::local)?;
    temp.write_all(bytes).map_err(Problem::local)?;
    temp.flush().map_err(Problem::local)?;
    publish(temp, dir, stem, ext).map_err(Problem::local)
}

fn export_info(r: &DownloadRequest, dir: &Path, stem: &str, export: Export) -> Result<Saved> {
    let (ext, label, bytes) = if export == Export::Text {
        ("txt", "文案", r.title.as_bytes().to_vec())
    } else {
        let fields = serde_json::json!({"id":r.aweme_id,"title":r.title,"author":r.author,
            "duration_ms":r.duration,"published":r.published,"page":r.page(),"images":r.images.len()});
        (
            "json",
            "作品信息",
            serde_json::to_vec_pretty(&fields).map_err(|_| Problem::invalid("无法导出作品信息"))?,
        )
    };
    let path = write_new(dir, stem, ext, &bytes)?;
    Ok(Saved::new(path, label.into(), bytes.len() as u64))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, io::Cursor};
    const VIDEO: &[u8] = include_bytes!("../tests/fixtures/av.bin");
    const SILENT: &[u8] = include_bytes!("../tests/fixtures/silent.bin");
    const URL: &str = "https://v.douyinvod.com/one";
    fn new_task(dir: &Path) -> (Worker, Task) {
        let (tx, _) = smol::channel::unbounded();
        let worker = Worker {
            id: 1,
            signal: Arc::default(),
            tx,
        };
        let r = DownloadRequest {
            aweme_id: "777".into(),
            title: "测试".into(),
            author: "目录".into(),
            duration: 1000,
            candidates: vec![Candidate {
                urls: vec![URL.to_string(), "https://v.douyinvod.com/two".into()],
                width: Some(96),
                height: Some(160),
                fps: Some(25.),
                codec: Some("avc".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let task = Task {
            request: Arc::new(r),
            dir: dir.to_owned(),
            key: library::key(),
            data: dir.to_owned(),
            plan: Plan::new(&Default::default()),
        };
        (worker, task)
    }
    fn body(bytes: &[u8]) -> Incoming {
        Incoming {
            url: URL.into(),
            status: 200,
            mime: "video/mp4".into(),
            length: Some(bytes.len() as u64),
            tag: Some("\"v1\"".into()),
            range: None,
            reader: Box::new(Cursor::new(bytes.to_vec())),
        }
    }
    fn range(n: usize) -> Incoming {
        let mut r = body(&VIDEO[n..]);
        r.status = 206;
        r.range = Some(format!("bytes {n}-{}/{}", VIDEO.len() - 1, VIDEO.len()));
        r
    }
    fn seed(task: &Task, n: usize) {
        let mut p = Partial::new(&task.dir, &task.data, &task.key, true).unwrap();
        p.reset(Representation::from_headers(
            URL,
            Some("\"v1\""),
            Some(VIDEO.len() as u64),
        ))
        .unwrap();
        p.write(&VIDEO[..n]).unwrap();
        assert!(p.park());
    }
    #[test]
    fn release_directory_check_leaves_user_files_untouched() {
        let dir = crate::test_dir();
        let old = dir.path().join("DouyinDesk-example.mp4");
        fs::write(&old, "retained").unwrap();
        check_save_path(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(old).unwrap(), "retained");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        let missing = dir.path().join("missing");
        assert!(check_save_path(&missing).is_err());
        assert!(!missing.exists());
    }
    #[test]
    fn save_is_atomic_and_falls_back_from_invalid_and_silent_sources() {
        let temp = crate::test_dir();
        let d = temp.path();
        let (w, mut t) = new_task(d);
        Arc::make_mut(&mut t.request).candidates[0].has_audio = Some(true);
        let stem = naming::stem(d, &t.request, &t.plan.template, None);
        let original = d.join(format!("{stem}.mp4"));
        fs::write(&original, "retained").unwrap();
        for invalid in [
            b"1234ftypisom12345678".as_slice(),
            SILENT,
            &VIDEO[..VIDEO.len() - 10],
        ] {
            let mut called = 0;
            let result = w
                .video(&t, d, |_, _, _| {
                    called += 1;
                    Ok(body(if called == 1 { invalid } else { VIDEO }))
                })
                .unwrap();
            assert_eq!(called, 2);
            assert_ne!(result.path, original);
            assert_eq!(fs::read(result.path).unwrap(), VIDEO);
            assert!(result.quality.contains("H.264") && result.quality.contains("AAC"));
        }
        assert_eq!(fs::read_to_string(original).unwrap(), "retained");
        assert!(!d.read_dir().unwrap().any(|e| e
            .unwrap()
            .path()
            .extension()
            .is_some_and(|v| v == "part")));
    }
    #[test]
    fn range_resume_restarts_when_etag_bounds_or_length_changed() {
        for case in 0..6 {
            let tmp = crate::test_dir();
            let d = tmp.path();
            let (w, t) = new_task(d);
            seed(&t, 110);
            let offsets = RefCell::new(Vec::new());
            let saved = w
                .video(&t, d, |_, offset, _| {
                    offsets.borrow_mut().push(offset);
                    if offset.is_none() || case == 5 {
                        return Ok(body(VIDEO));
                    }
                    let mut r = range(110);
                    match case {
                        1 => r.tag = Some("\"v2\"".into()),
                        2 => r.range = Some("bytes 100-999/1000".into()),
                        3 => r.length = Some(888),
                        4 => r.url.push('x'),
                        _ => {}
                    }
                    Ok(r)
                })
                .unwrap();
            assert_eq!(fs::read(saved.path).unwrap(), VIDEO);
            assert_eq!(
                *offsets.borrow(),
                if matches!(case, 0 | 5) {
                    vec![Some(110)]
                } else {
                    vec![Some(110), None]
                }
            );
        }
    }
    #[test]
    fn network_failure_retries_with_verified_range() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (w, t) = new_task(d);
        let mut calls = 0;
        let result = w
            .video(&t, d, |_, offset, _| {
                calls += 1;
                if calls == 1 {
                    let mut r = body(&VIDEO[..300]);
                    r.length = Some(VIDEO.len() as u64);
                    return Ok(r);
                }
                assert_eq!(offset, Some(300));
                Ok(range(300))
            })
            .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(fs::read(result.path).unwrap(), VIDEO);
    }
    #[test]
    fn rejects_bad_mime_oversize_or_content_without_length() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (w, t) = new_task(d);
        for mode in 0..3 {
            let result = w.video(&t, d, |_, _, _| {
                let mut r = body(if mode == 0 {
                    &VIDEO[..VIDEO.len() - 12]
                } else {
                    VIDEO
                });
                match mode {
                    0 => r.length = None,
                    1 => r.length = Some(MAX_TOTAL_BYTES + 1),
                    _ => r.mime = "text/html".into(),
                }
                Ok(r)
            });
            assert!(result.is_err());
        }
        let result = w
            .video(&t, d, |_, _, _| {
                let mut r = body(VIDEO);
                r.length = None;
                Ok(r)
            })
            .unwrap();
        assert_eq!(result.bytes, VIDEO.len() as u64);
        assert_eq!(progress("", 100, None, 1.).1, None);
        assert_eq!(progress("", 100, Some(400), 1.).1, Some(0.25));
    }
    #[test]
    fn strict_choice_protects_quality_and_automatic_mode_reports_downgrade() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (w, mut t) = new_task(d);
        Arc::make_mut(&mut t.request).candidates[0].width = Some(1080);
        t.plan.strict = true;
        assert!(w.video(&t, d, |_, _, _| Ok(body(VIDEO))).is_err());
        t.plan.strict = false;
        assert!(w
            .video(&t, d, |_, _, _| Ok(body(VIDEO)))
            .unwrap()
            .warning
            .is_some());
        t.plan.variant = Some(t.request.candidates[0].variant());
        assert!(w.video(&t, d, |_, _, _| Ok(body(VIDEO))).is_err());
    }
    #[test]
    fn user_cancel_drops_part_and_pause_keeps_a_verified_checkpoint() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (w, t) = new_task(d);
        seed(&t, 80);
        w.signal.pause();
        assert_eq!(
            w.video(&t, d, |_, _, _| panic!()).unwrap_err().kind,
            Kind::Paused
        );
        let p = Partial::new(d, d, &t.key, true).unwrap();
        assert_eq!(p.bytes, 80);
        assert!(p.park());
        w.signal.cancel();
        assert_eq!(
            w.video(&t, d, |_, _, _| panic!()).unwrap_err().kind,
            Kind::Cancelled
        );
        let p = Partial::new(d, d, &t.key, true).unwrap();
        assert_eq!(p.bytes, 0);
    }
    #[test]
    fn exports_do_not_leak_addresses_or_overwrite_prior_files() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (w, mut t) = new_task(d);
        t.plan.export = Export::Json;
        let first = w.download(&t).unwrap();
        let second = w.download(&t).unwrap();
        assert_ne!(first.path, second.path);
        let value = fs::read_to_string(first.path).unwrap();
        assert!(!value.contains("douyinvod"));
        assert!(value.contains("video/777"));
        t.plan.export = Export::Text;
        assert_eq!(
            fs::read_to_string(w.download(&t).unwrap().path).unwrap(),
            "测试"
        );
    }

    struct Chunks<R> {
        input: R,
        max: usize,
    }
    impl<R: Read> Read for Chunks<R> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let cap = out.len().min(self.max);
            self.input.read(&mut out[..cap])
        }
    }
    fn padded(n: usize) -> Arc<[u8]> {
        let mut movie = VIDEO.to_vec();
        movie.extend((n as u32).to_be_bytes());
        movie.extend(b"free");
        movie.resize(VIDEO.len() + n, 0x2a);
        movie.into()
    }
    fn chunked(movie: Arc<[u8]>, packet: usize) -> Incoming {
        let mut response = body(&[]);
        response.length = Some(movie.len() as u64);
        response.reader = Box::new(Chunks {
            input: Cursor::new(movie),
            max: packet,
        });
        response
    }
    #[test]
    fn coalesces_small_packets_and_handles_split_headers() {
        let dir = crate::test_dir();
        let d = dir.path();
        let (worker, task) = new_task(d);
        for packet in [1, 3, 1430, 4096, 16384, 131072] {
            let movie = padded(1024 * 1024);
            let mut part = Partial::new(d, d, &task.key, true).unwrap();
            let media = worker
                .stream(
                    chunked(movie.clone(), packet),
                    &mut part,
                    &task.request.candidates[0],
                    1000,
                    &task.plan,
                )
                .unwrap();
            assert_eq!(media.bytes, movie.len() as u64);
            assert_eq!(fs::read(part.file.path()).unwrap().as_slice(), &*movie);
            assert!(
                part.writes <= 20,
                "{} writes for {packet}-byte packets",
                part.writes
            );
            part.clear();
        }
    }

    #[test]
    fn processing_shared_resources_does_not_merge_incompatible_quality() {
        let d = crate::test_dir();
        let (worker, mut task) = new_task(d.path());
        let q = &mut Arc::make_mut(&mut task.request).candidates[0];
        q.fps = Some(60.);
        task.plan.variant = Some(q.variant());
        assert!(worker
            .video(&task, d.path(), |_, _, _| Ok(body(VIDEO)))
            .is_err());
        let q = &mut Arc::make_mut(&mut task.request).candidates[0];
        q.fps = Some(25.);
        q.codec = Some("hevc".into());
        task.plan.variant = Some(q.variant());
        assert!(worker
            .video(&task, d.path(), |_, _, _| Ok(body(VIDEO)))
            .is_err());
    }

    // Kept out of the regular regression run. It writes ~400 MiB into a
    // temporary directory and compares wall time only within the same run.
    #[test]
    #[ignore = "local throughput benchmark"]
    fn measure_packet_writes() {
        let dir = crate::test_dir();
        let d = dir.path();
        let (worker, task) = new_task(d);
        let movie = padded(16 * 1024 * 1024);
        for packet in [4096, 16384] {
            let mut before = Vec::new();
            let mut after = Vec::new();
            let mut counts = (0, 0);
            for iteration in 0..6 {
                for optimized in [iteration % 2 == 1, iteration % 2 == 0] {
                    let mut response = chunked(movie.clone(), packet);
                    let mut part = Partial::new(d, d, &task.key, true).unwrap();
                    let start = Instant::now();
                    if optimized {
                        let media = worker
                            .stream(
                                response,
                                &mut part,
                                &task.request.candidates[0],
                                1000,
                                &task.plan,
                            )
                            .unwrap();
                        assert_eq!(media.bytes, movie.len() as u64);
                    } else {
                        // Identical integrity, hashing, and checkpoint work;
                        // compare only the read/write strategy.
                        let rep = Representation::from_headers(
                            &response.url,
                            response.tag.as_deref(),
                            response.length,
                        );
                        part.reset(rep).unwrap();
                        let mut buffer = vec![0; 128 * 1024];
                        response.reader.read_exact(&mut buffer[..12]).unwrap();
                        part.write(&buffer[..12]).unwrap();
                        loop {
                            let n = response.reader.read(&mut buffer).unwrap();
                            if n == 0 {
                                break;
                            }
                            part.write(&buffer[..n]).unwrap();
                        }
                        part.file.flush().unwrap();
                        let media = media::inspect(part.file.as_file_mut()).unwrap().unwrap();
                        assert_eq!(media.bytes, movie.len() as u64);
                    }
                    let ms = start.elapsed().as_secs_f64() * 1000.;
                    if iteration > 0 {
                        if optimized {
                            after.push(ms);
                            counts.1 = part.writes;
                        } else {
                            before.push(ms);
                            counts.0 = part.writes;
                        }
                    }
                    part.clear();
                }
            }
            before.sort_by(f64::total_cmp);
            after.sort_by(f64::total_cmp);
            println!("BENCH packet={packet} bytes={} per_packet_writes={} combined_writes={} per_packet_ms={:.2} combined_ms={:.2} rounds=5",movie.len(),counts.0,counts.1,before[2],after[2]);
            assert!(counts.1 < counts.0);
        }
    }

    #[test]
    fn mislabeled_mirror_never_wins_over_a_better_verified_copy() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (worker, mut task) = new_task(d);
        let rates = &mut Arc::make_mut(&mut task.request).candidates[0];
        rates.width = Some(160);
        rates.height = Some(96);
        rates.fps = Some(30.);
        let mut attempts = 0;
        let saved = worker
            .video(&task, d, |_, offset, _| {
                attempts += 1;
                assert_eq!(offset, None);
                Ok(body(if attempts == 1 { VIDEO } else { SILENT }))
            })
            .unwrap();
        assert_eq!(attempts, 2);
        assert!(saved.warning.is_none());
        assert_eq!(fs::read(saved.path).unwrap(), SILENT);
        let mut fallback_calls = 0;
        let fallback = worker
            .video(&task, d, |_, _, _| {
                fallback_calls += 1;
                if fallback_calls == 1 {
                    Ok(body(VIDEO))
                } else {
                    Err(Problem::network())
                }
            })
            .unwrap();
        assert_eq!(fs::read(fallback.path).unwrap(), VIDEO);
        assert!(fallback.warning.unwrap().contains("降低画质"));
        assert!(!d
            .read_dir()
            .unwrap()
            .flatten()
            .any(|e| e.path().extension().is_some_and(|e| e == "part")));
    }
    #[test]
    fn user_cancel_must_not_promote_a_waiting_lower_quality_copy() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (w, mut t) = new_task(d);
        Arc::make_mut(&mut t.request).candidates[0].fps = Some(60.);
        let mut calls = 0;
        let err = w
            .video(&t, d, |_, _, s| {
                calls += 1;
                if calls == 2 {
                    s.cancel();
                    return Err(Problem::network());
                }
                Ok(body(VIDEO))
            })
            .unwrap_err();
        assert_eq!(err.kind, Kind::Cancelled);
        assert_eq!(
            d.read_dir()
                .unwrap()
                .flatten()
                .filter(|f| f.path().is_file())
                .count(),
            0
        );
    }
    #[test]
    fn explicit_audio_requirement_is_shared_across_mirrors() {
        let tmp = crate::test_dir();
        let d = tmp.path();
        let (w, mut t) = new_task(d);
        let request = Arc::make_mut(&mut t.request);
        let mut lower = request.candidates[0].clone();
        lower.urls = vec!["https://v.douyinvod.com/complete".into()];
        lower.has_audio = Some(true);
        request.candidates[0].fps = Some(30.);
        request.candidates.push(lower);
        let saved = w
            .video(&t, d, |url, _, _| {
                Ok(body(if url.ends_with("complete") {
                    VIDEO
                } else {
                    SILENT
                }))
            })
            .unwrap();
        assert_eq!(fs::read(saved.path).unwrap(), VIDEO);
    }
}

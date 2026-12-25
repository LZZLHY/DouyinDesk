//! Work metadata and policies shared by preview, picker, retries and workers.
use crate::{
    clip,
    navigation::{host_is, valid_id},
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use url::Url;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub urls: Vec<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bitrate: Option<u64>,
    pub size: Option<u64>,
    pub fps: Option<f64>,
    pub codec: Option<String>,
    pub label: Option<String>,
    pub format: Option<String>,
    pub has_audio: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct DownloadRequest {
    pub aweme_id: String,
    pub title: String,
    pub author: String,
    pub candidates: Vec<Candidate>,
    pub cover: Vec<String>,
    pub images: Vec<Vec<String>>,
    pub duration: u64,
    pub published: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Preview {
    pub aweme_id: String,
    pub needs_detail: bool,
    pub title: String,
    pub author: String,
    pub cover: Vec<String>,
    pub duration: u64,
    pub variants: Vec<Candidate>,
    pub published: Option<u64>,
    pub image_count: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Best,
    Compatible,
    Small,
    Ask,
}
impl Mode {
    pub const ALL: [Self; 4] = [Self::Best, Self::Compatible, Self::Small, Self::Ask];
    pub fn label(self) -> &'static str {
        match self {
            Self::Best => "最高画质",
            Self::Compatible => "兼容优先",
            Self::Small => "节省空间",
            Self::Ask => "每次询问",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Export {
    #[default]
    Work,
    Cover,
    Text,
    Json,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: String,
    pub fps_milli: u32,
    pub bitrate: Option<u64>,
}

impl Candidate {
    fn pixels(&self) -> u64 {
        u64::from(self.width.unwrap_or(0)) * u64::from(self.height.unwrap_or(0))
    }
    pub fn variant(&self) -> Variant {
        Variant {
            width: self.width,
            height: self.height,
            codec: self.codec_name().to_owned(),
            fps_milli: (self.fps.unwrap_or(0.) * 1000.).round() as u32,
            bitrate: self.bitrate,
        }
    }
    pub fn codec_name(&self) -> &'static str {
        match self
            .codec
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "avc" | "avc1" | "h264" | "h.264" => "H.264",
            "hevc" | "hvc1" | "h265" | "bytevc1" => "HEVC",
            "av1" | "av01" => "AV1",
            _ => "",
        }
    }
    pub fn resolution(&self) -> String {
        if let (Some(w), Some(h)) = (self.width, self.height) {
            format!("{w}×{h}")
        } else {
            "分辨率未知".into()
        }
    }
    pub fn label(&self) -> String {
        let mut fields = Vec::new();
        if self.pixels() > 0 {
            fields.push(self.resolution());
        }
        if let Some(rate) = self.fps {
            fields.push(format!("{} fps", fps(rate)));
        }
        let codec = self.codec_name();
        if !codec.is_empty() {
            fields.push(codec.to_owned());
        }
        if let Some(rate) = self.bitrate {
            fields.push(bitrate(rate));
        }
        if fields.is_empty() {
            "原始 MP4".into()
        } else {
            fields.join(" · ")
        }
    }
    pub fn estimated_size(&self, duration: u64) -> Option<u64> {
        self.size.or_else(|| {
            (duration > 0)
                .then(|| self.bitrate?.checked_mul(duration)?.checked_div(8000))
                .flatten()
        })
    }
    pub fn dash(&self) -> bool {
        self.format
            .as_deref()
            .is_some_and(|f| f.to_ascii_lowercase().contains("dash"))
            || (!self.urls.is_empty()
                && self
                    .urls
                    .iter()
                    .all(|url| url.to_ascii_lowercase().contains("/play/dash")))
    }
    fn sanitize(&mut self) {
        self.width = self.width.filter(|n| (1..=32768).contains(n));
        self.height = self.height.filter(|n| (1..=32768).contains(n));
        self.fps = self.fps.filter(|n| n.is_finite() && *n > 0. && *n <= 480.);
        self.bitrate = self.bitrate.filter(|n| *n > 0 && *n <= 10_000_000_000);
        self.size = self.size.filter(|n| *n > 0);
        self.codec = self.codec.as_deref().map(|v| clip(v, 16));
        self.label = self.label.as_deref().map(|v| clip(v, 80));
        self.format = self.format.as_deref().map(|v| clip(v, 16));
    }
}

pub fn allowed(value: &str) -> bool {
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
            "douyinpic.com",
            "byteimg.com",
            "bytedance.com",
            "byteimg.cn",
            "douyinstatic.com",
        ]
        .iter()
        .any(|domain| host_is(host, domain))
}

fn filter_urls(urls: &mut Vec<String>) {
    let mut unique = HashSet::new();
    urls.retain(|u| allowed(u) && unique.insert(u.clone()));
    urls.truncate(5);
}

impl DownloadRequest {
    pub fn validate(mut self) -> Result<Self, &'static str> {
        if !valid_id(&self.aweme_id) || self.aweme_id == "0" {
            return Err("作品编号无效，请刷新页面");
        }
        self.title = clip(&self.title, 500);
        self.author = clip(&self.author, 100);
        self.duration = self.duration.min(86_400_000);
        self.published = self.published.filter(|t| *t > 0 && *t < 253402300800);
        filter_urls(&mut self.cover);
        if !self.images.is_empty() {
            if self.images.len() > 60 {
                return Err("每个图集最多保存 60 张图片");
            }
            self.candidates.clear();
            for image in &mut self.images {
                filter_urls(image);
                if image.is_empty() {
                    return Err("图集缺少可用图片，请刷新后重试");
                }
            }
        } else {
            self.candidates.truncate(80);
            self.candidates.retain_mut(|c| {
                if c.dash() {
                    return false;
                }
                c.sanitize();
                c.urls
                    .retain(|v| !v.to_ascii_lowercase().contains("/play/dash"));
                filter_urls(&mut c.urls);
                !c.urls.is_empty()
            });
            if self.candidates.is_empty() && self.cover.is_empty() {
                return Err("没有可用的完整 MP4，已跳过纯视频流或无效地址");
            }
        }
        Ok(self)
    }
    pub fn page(&self) -> String {
        page(&self.aweme_id, !self.images.is_empty())
    }
    pub fn title(&self) -> &str {
        if !self.title.is_empty() {
            &self.title
        } else if self.images.is_empty() {
            "抖音视频"
        } else {
            "抖音图集"
        }
    }
    pub fn clear_links(&mut self) {
        self.candidates.clear();
        self.cover.clear();
        for image in &mut self.images {
            image.clear();
        }
    }
}
pub fn page(id: &str, photos: bool) -> String {
    format!(
        "https://www.douyin.com/{}/{id}",
        if photos { "note" } else { "video" }
    )
}

impl Preview {
    pub fn sanitized(mut self) -> Option<Self> {
        if !valid_id(&self.aweme_id) || self.aweme_id == "0" || self.image_count > 60 {
            return None;
        }
        self.title = clip(&self.title, 180);
        self.author = clip(&self.author, 64);
        self.duration = self.duration.min(86_400_000);
        filter_urls(&mut self.cover);
        self.variants.truncate(80);
        for v in &mut self.variants {
            v.urls.clear();
            v.sanitize();
        }
        self.variants.retain(|v| !v.dash());
        Some(self)
    }
    pub fn subtitle(&self, top: Option<&Candidate>, compact: bool) -> String {
        if self.needs_detail {
            return "点击下载，将打开这条作品的详情获取完整资源".to_string();
        }
        let mut fields = Vec::new();
        if !self.author.is_empty() {
            fields.push(format!("@{}", clip(&self.author, 20)));
        }
        if self.image_count > 0 {
            fields.push(format!("{} 张图片", self.image_count));
        } else {
            if self.duration > 0 {
                fields.push(clock(self.duration));
            }
            if let Some(top) = top {
                if compact {
                    fields.push(top.resolution());
                }
                if let Some(rate) = top.fps {
                    fields.push(format!("{} fps", fps(rate)));
                }
                if !top.codec_name().is_empty() {
                    fields.push(top.codec_name().to_string());
                }
                if !compact {
                    if let Some(rate) = top.bitrate {
                        fields.push(bitrate(rate));
                    }
                }
                if let Some(n) = top.estimated_size(self.duration) {
                    fields.push(format!("约 {}", size(n)));
                }
            }
        }
        fields.join("  ·  ")
    }
}

pub fn rank(candidates: &[Candidate], mode: Mode, duration: u64) -> Vec<&Candidate> {
    let has_sound = candidates
        .iter()
        .any(|c| !c.dash() && c.has_audio == Some(true));
    let mut list: Vec<_> = candidates
        .iter()
        .filter(|c| !c.dash() && (!has_sound || c.has_audio != Some(false)))
        .collect();
    list.sort_by_cached_key(|c| {
        use std::cmp::Reverse;
        let pixels = c.pixels();
        let avc = c.codec_name() == "H.264";
        // Bitrate breaks ties between like codecs. Cross-codec bitrate alone
        // is an unreliable indicator. Unknown dimensions are always last.
        let tier = match c.codec_name() {
            "AV1" => 3,
            "HEVC" => 2,
            "H.264" => 1,
            _ => 0,
        };
        let compact = if mode == Mode::Small {
            c.estimated_size(duration).unwrap_or(u64::MAX)
        } else {
            0
        };
        let fit = mode == Mode::Small && (pixels == 0 || pixels < 480 * 640);
        (
            mode == Mode::Compatible && !avc,
            fit,
            compact,
            Reverse(pixels),
            Reverse((c.fps.unwrap_or(0.) * 1000.).round() as u32),
            Reverse(tier),
            Reverse(c.bitrate),
            Reverse(c.size),
        )
    });
    list
}

pub fn size(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2} GB", n as f64 / 1e9)
    } else if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else if n < 1000 {
        format!("{n} B")
    } else {
        format!("{:.0} KB", n as f64 / 1e3)
    }
}
pub fn bitrate(n: u64) -> String {
    if n < 1_000_000 {
        format!("{:.0} kbps", n as f64 / 1000.)
    } else {
        format!("{:.1} Mbps", n as f64 / 1e6)
    }
}
pub fn fps(rate: f64) -> String {
    let n = format!("{rate:.2}");
    n.trim_end_matches('0').trim_end_matches('.').to_owned()
}
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate(width: u32, codec: &str, fps: f64, size: u64) -> Candidate {
        Candidate {
            width: Some(width),
            height: Some(1080),
            codec: Some(codec.into()),
            size: Some(size),
            fps: Some(fps),
            urls: vec!["https://v.douyinvod.com/movie".into()],
            ..Default::default()
        }
    }
    #[test]
    fn policy_and_estimates() {
        let mut list = vec![
            candidate(1920, "hevc", 30., 500),
            candidate(1280, "avc", 60., 250),
            candidate(1920, "hevc", 60., 800),
        ];
        let mut dash = candidate(4000, "av1", 60., 700);
        dash.format = Some("dash".into());
        list.push(dash);
        assert_eq!(rank(&list, Mode::Best, 30_000)[0].size, Some(800));
        assert_eq!(rank(&list, Mode::Compatible, 30_000)[0].size, Some(250));
        assert_eq!(rank(&list, Mode::Small, 30_000)[0].size, Some(250));
        list[1].size = None;
        list[1].bitrate = Some(8000000);
        assert_eq!(list[1].estimated_size(30_000), Some(30_000_000));
        assert_eq!(clock(3700000), "1:01:40");
        assert_eq!(fps(29.97), "29.97");
    }
    #[test]
    fn rechecks_sources_and_filters_bad_gallery_entries() {
        for s in [
            "https://bad-douyin.com/a",
            "http://douyin.com/a",
            "https://u@douyin.com/a",
            "https://douyin.com:81/a",
            "https://127.0.0.1/",
        ] {
            assert!(!allowed(s));
        }
        assert!(allowed("https://p1.douyinpic.com/a"));
        let r = DownloadRequest {
            aweme_id: "123".into(),
            images: vec![vec!["https://example.org/1".into()]],
            ..Default::default()
        };
        assert!(r.validate().is_err());
    }
}

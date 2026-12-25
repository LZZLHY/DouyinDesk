//! Windows filename policy. Templates can only produce a single component.
use crate::{
    library::{self, TEMPLATE},
    media::Media,
    quality::{self, DownloadRequest},
};
use std::{
    io,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

pub const PARTS: [&str; 8] = [
    "作者",
    "标题",
    "作品ID",
    "发布时间",
    "下载时间",
    "分辨率",
    "帧率",
    "编码",
];
pub fn valid_template(value: &str) -> bool {
    if value.trim().is_empty()
        || value.chars().count() > 160
        || value
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
    {
        return false;
    }
    let mut rest = value.to_owned();
    let mut token = false;
    for name in PARTS {
        let key = format!("{{{name}}}");
        if rest.contains(&key) {
            token = true;
            rest = rest.replace(&key, "");
        }
    }
    token && !rest.contains(['{', '}'])
}

pub fn timestamp(unix: u64) -> String {
    let t = date(unix, true);
    t.split_once(' ')
        .map(|(date, clock)| format!("{} {}", date, clock.replace('-', ":")))
        .unwrap_or(t)
}
pub fn date(unix: u64, with_time: bool) -> String {
    let Some(t) = unix
        .checked_add(11_644_473_600)
        .and_then(|s| s.checked_mul(10_000_000))
    else {
        return "未知日期".into();
    };
    let file = FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: both structures live through the calls, NULL uses the system zone.
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err()
        {
            return "未知日期".into();
        }
    }
    let mut result = format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay);
    if with_time {
        result.push_str(&format!(
            " {:02}-{:02}-{:02}",
            local.wHour, local.wMinute, local.wSecond
        ));
    }
    result
}

pub fn safe(value: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0;
    for c in value.trim().chars() {
        let c = match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' => continue,
            c if c.is_control() || c.is_whitespace() => ' ',
            c => c,
        };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        if units + c.len_utf16() > max_units {
            break;
        }
        units += c.len_utf16();
        out.push(c);
    }
    out.truncate(out.trim_end_matches([' ', '.']).len());
    let stem = out
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let dos = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) || ["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p)
            .is_some_and(|s| s.chars().count() == 1 && "123456789¹²³⁴⁵⁶⁷⁸⁹".contains(s))
    });
    if dos {
        out.insert(0, '_');
    }
    out
}

pub fn directory(base: &Path, request: &DownloadRequest, by_author: bool) -> io::Result<PathBuf> {
    if !by_author {
        return Ok(base.to_owned());
    }
    let name = safe(&request.author, 50);
    let dir = base.join(if name.is_empty() { "未署名" } else { &name });
    match std::fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(&dir)?;
    use std::os::windows::fs::MetadataExt;
    if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other("作者目录不可用，请检查同名文件或链接"));
    }
    Ok(dir)
}

pub fn stem(
    dir: &Path,
    request: &DownloadRequest,
    template: &str,
    media: Option<&Media>,
) -> String {
    let template = if valid_template(template) {
        template
    } else {
        TEMPLATE
    };
    let template = if request.author.trim().is_empty() && template == TEMPLATE {
        "{标题} [{作品ID}]"
    } else {
        template
    };
    let id = &request.aweme_id;
    let mut result = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        result.push_str(before);
        let Some((key, after)) = after.split_once('}') else {
            break;
        };
        result.push_str(&match key {
            "作者" if request.author.trim().is_empty() => "未署名".to_owned(),
            "作者" => safe(&request.author, 48),
            "标题" => safe(request.title(), 160),
            "作品ID" => id.clone(),
            "发布时间" => request
                .published
                .map(|v| date(v, false))
                .unwrap_or_else(|| "未知日期".into()),
            "下载时间" => date(library::now(), true),
            "分辨率" => media
                .map(|m| format!("{}x{}", m.width, m.height))
                .unwrap_or_else(|| "原尺寸".into()),
            "帧率" => media
                .map(|m| format!("{}fps", quality::fps(m.fps)))
                .unwrap_or_default(),
            "编码" => media.map(|m| m.codec.clone()).unwrap_or_default(),
            _ => String::new(),
        });
        rest = after;
    }
    result.push_str(rest);
    // Reserve space for optional sidecars, collision suffix and extension.
    let budget = 240usize
        .saturating_sub(dir.as_os_str().len())
        .clamp(48, 180);
    let mut out = safe(&result, budget);
    if template.contains("{作品ID}") && !out.contains(id) {
        let suffix = format!(" [{id}]");
        out = safe(&result, budget.saturating_sub(suffix.len()));
        out.push_str(&suffix);
    }
    if out.is_empty() {
        out = format!("抖音作品 [{id}]");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_are_safe_and_long_titles_keep_the_id() {
        for s in ["CON", "com1.txt", "Lpt¹.mp4", "nul.", "PRN .jpg"] {
            assert!(safe(s, 60).starts_with('_'));
        }
        assert_eq!(safe("a:/b?  .", 50), "a__b_");
        assert_eq!(safe("👋👋👋", 5), "👋👋");
        assert!(valid_template(TEMPLATE));
        assert!(!valid_template("../{标题}"));
        assert!(!valid_template("{错误}"));
        let r = DownloadRequest {
            title: "📝".repeat(500),
            author: "../A".into(),
            aweme_id: "1234567890123456789".into(),
            ..Default::default()
        };
        let result = stem(Path::new(r"D:\Video"), &r, TEMPLATE, None);
        assert!(result.ends_with("[1234567890123456789]"));
        assert!(!result.contains('/'));
        assert!(result.encode_utf16().count() <= 180);
    }
    #[test]
    fn user_text_cannot_inject_template_fields() {
        let r = DownloadRequest {
            title: "literal {下载时间}".into(),
            ..Default::default()
        };
        assert_eq!(stem(Path::new(r"D:\"), &r, "{标题}", None), r.title);
    }
}

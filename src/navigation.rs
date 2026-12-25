//! Address-bar parsing and the trust boundary shared by navigation and IPC.
use url::Url;

pub const HOME: &str = "https://www.douyin.com/";
const INVALID: &str = "请输入抖音网址，或粘贴包含链接的分享文案";

pub fn host_is(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

pub fn web_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    let host = url.host_str()?;
    (matches!(url.scheme(), "http" | "https")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && (host_is(host, "douyin.com") || host_is(host, "iesdouyin.com")))
    .then_some(url)
}

pub fn parse_address(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty() || text.len() > 16_384 {
        return Err(INVALID);
    }
    let lower = text.to_ascii_lowercase();
    let start = lower
        .find("https://")
        .into_iter()
        .chain(lower.find("http://"))
        .min();
    let token = text[start.unwrap_or(0)..]
        .split(|ch: char| ch.is_whitespace() || "，。？！；【】《》“”‘’（）<>\"'、｜".contains(ch))
        .next()
        .unwrap_or_default()
        .trim_end_matches(['.', ',', ';', ')', ']', '!']);
    if token.is_empty() || token.contains('\\') || token.len() > 4096 {
        return Err(INVALID);
    }
    let input = if start.is_some() {
        token.to_owned()
    } else {
        format!("https://{token}")
    };
    let mut url = web_url(&input).ok_or(INVALID)?;
    url.set_scheme("https").map_err(|_| INVALID)?;
    // A mobile sharing page often opens the phone app instead of the web player.
    if let Some(canonical) = desktop_video(&url) {
        return Ok(canonical);
    }
    Ok(url.into())
}

pub fn desktop_video(url: &Url) -> Option<String> {
    let id = url
        .path()
        .strip_prefix("/share/video/")?
        .trim_end_matches('/');
    valid_id(id).then(|| format!("{HOME}video/{id}"))
}

pub fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_share_messages_and_bare_hosts() {
        for (text, want) in [
            (
                "  复制这段话，打开抖音 https://v.douyin.com/Ab_3-4/。 12/15",
                "https://v.douyin.com/Ab_3-4/",
            ),
            (
                "www.douyin.com/video/123",
                "https://www.douyin.com/video/123",
            ),
            (
                "HTTP://Douyin.com/?modal_id=123&source=test",
                "https://douyin.com/?modal_id=123&source=test",
            ),
            (
                "【链接】https://www.iesdouyin.com/share/video/123456/?from=app",
                "https://www.douyin.com/video/123456",
            ),
        ] {
            assert_eq!(parse_address(text).as_deref(), Ok(want));
        }
    }

    #[test]
    fn rejects_non_douyin_and_credentials() {
        for input in [
            "",
            "javascript:alert(1)",
            "file:///X:/f",
            "https://douyin.com.evil.org",
            "baddouyin.com",
            "http://user@douyin.com",
            "https://douyin.com:8888/",
            "ftp://www.douyin.com",
            "https://evil.test/?next=https://douyin.com",
            "douyin.com\\@example.com",
        ] {
            assert!(parse_address(input).is_err(), "{input}");
        }
    }
}

pub fn work_id(value: &str) -> Option<String> {
    let url = web_url(value)?;
    let query = |name: &str| {
        url.query_pairs()
            .find_map(|(k, v)| (k == name && valid_id(&v)).then(|| v.into_owned()))
    };
    query("modal_id")
        .or_else(|| {
            let path = url.path().trim_end_matches('/');
            ["/video/", "/note/", "/share/video/"]
                .into_iter()
                .find_map(|prefix| {
                    let id = path.strip_prefix(prefix)?;
                    valid_id(id).then(|| id.to_owned())
                })
        })
        .or_else(|| query("vid"))
}
pub fn multiple_links(text: &str) -> bool {
    if text.len() > 256 * 1024 {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    lower.match_indices("douyin.com").nth(1).is_some()
        || lower.match_indices("://").nth(1).is_some()
}
pub const MAX_IMPORT: usize = 100;
#[derive(Default, Debug)]
pub struct LinkReview {
    pub links: Vec<String>,
    pub repeated: usize,
    pub rejected: usize,
}
pub fn work_links(value: &str) -> Result<Vec<String>, &'static str> {
    review_links(value).map(|r| r.links)
}
pub fn review_links(value: &str) -> Result<LinkReview, &'static str> {
    if value.len() > 256 * 1024 {
        return Err("请导入不超过 256 KB 的链接文本");
    }
    let mut out = LinkReview::default();
    let mut seen = std::collections::HashSet::new();
    for token in value
        .split(|ch: char| ch.is_whitespace() || "，。？！；【】《》“”‘’（）<>\"'、｜".contains(ch))
    {
        let lower = token.to_ascii_lowercase();
        if token.is_empty() || !(lower.contains("douyin.com") || lower.contains("://")) {
            continue;
        }
        let Ok(url) = parse_address(token) else {
            out.rejected += 1;
            continue;
        };
        let Some(parsed) = web_url(&url) else {
            out.rejected += 1;
            continue;
        };
        let key = if let Some(id) = work_id(&url).filter(|id| id != "0") {
            id
        } else if parsed.host_str() == Some("v.douyin.com")
            && parsed.path().trim_matches('/').len() >= 2
        {
            parsed.path().to_owned()
        } else {
            out.rejected += 1;
            continue;
        };
        if seen.insert(key) {
            out.links.push(url);
        } else {
            out.repeated += 1;
        }
        if out.links.len() > MAX_IMPORT {
            return Err("每次最多识别 100 个不同作品，请分批导入");
        }
    }
    if out.links.is_empty() {
        Err("没有找到作品链接，请粘贴视频、图文或抖音分享短链")
    } else {
        Ok(out)
    }
}
#[cfg(test)]
mod import_tests {
    use super::*;
    #[test]
    fn import_only_explicit_works_and_deduplicate() {
        let links=work_links("分享 https://v.douyin.com/abc/。 https://www.douyin.com/video/222?share=1\nhttps://www.douyin.com/?modal_id=222\nhttps://www.douyin.com/note/333").unwrap();
        assert_eq!(links.len(), 3);
        assert_eq!(work_id(&links[2]).as_deref(), Some("333"));
        for v in [
            "https://example.net/",
            "https://douyin.com/",
            "https://www.douyin.com/user/123",
            "https://bad-douyin.com/video/111",
        ] {
            assert!(work_links(v).is_err());
        }
        assert!(work_links(
            &(1..=MAX_IMPORT + 1)
                .map(|n| format!("https://www.douyin.com/video/{n}\n"))
                .collect::<String>()
        )
        .is_err());
    }

    #[test]
    fn review_counts_duplicates_shortlinks_and_unrelated_urls() {
        let r=review_links(" https://www.douyin.com/video/123?from=user \nhttps://www.douyin.com/?modal_id=123 https://www.douyin.com/note/124 https://v.douyin.com/qq/ https://v.douyin.com/qq/ https://example.org/other https://www.douyin.com/user/333").unwrap();
        assert_eq!(r.links.len(), 3);
        assert_eq!(r.repeated, 2);
        assert_eq!(r.rejected, 2);
        let hundred = (1..=100)
            .map(|i| format!("https://www.douyin.com/video/{i}\n"))
            .collect::<String>();
        assert_eq!(review_links(&hundred).unwrap().links.len(), 100);
        assert!(review_links(&(hundred + "https://www.douyin.com/video/101")).is_err());
    }
}

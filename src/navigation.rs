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

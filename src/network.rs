//! All page-provided URLs, including redirects, pass through the same policy.
use crate::{quality::allowed, settings};
use std::{
    io::{self, Read},
    sync::{
        atomic::{AtomicU8, Ordering},
        OnceLock,
    },
    time::{Duration, Instant},
};
use url::Url;
const UA:&str="Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cancelled,
    Paused,
    Network,
    Expired,
    Limited,
    Invalid,
    Local,
    Range,
}
#[derive(Clone, Debug)]
pub struct Problem {
    pub kind: Kind,
    pub message: String,
    pub checkpoint: bool,
}
impl Problem {
    pub fn new(kind: Kind, why: impl Into<String>) -> Self {
        Self {
            kind,
            message: why.into(),
            checkpoint: false,
        }
    }
    pub fn invalid(why: impl Into<String>) -> Self {
        Self::new(Kind::Invalid, why)
    }
    pub fn network() -> Self {
        Self::new(Kind::Network, "连接中断，请检查网络后重试")
    }
    pub fn local(e: io::Error) -> Self {
        Self::new(
            Kind::Local,
            format!("保存失败 · {}", settings::describe_error(&e)),
        )
    }
    pub fn stop(&self) -> bool {
        matches!(
            self.kind,
            Kind::Paused | Kind::Cancelled | Kind::Local | Kind::Limited
        )
    }
    pub fn action(&self) -> &'static str {
        match self.kind {
            Kind::Expired => "重新识别",
            Kind::Local => "更换位置",
            Kind::Limited => "稍后重试",
            _ => "重试",
        }
    }
}
pub type Result<T> = std::result::Result<T, Problem>;

#[derive(Default, Debug)]
pub struct Signal(AtomicU8);
impl Signal {
    pub fn cancel(&self) {
        self.0.store(2, Ordering::Release);
    }
    pub fn pause(&self) {
        let _ = self
            .0
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
    }
    pub fn check(&self) -> Result<()> {
        match self.0.load(Ordering::Acquire) {
            2 => Err(Problem::new(Kind::Cancelled, "已取消")),
            1 => Err(Problem::new(Kind::Paused, "已暂停")),
            _ => Ok(()),
        }
    }
    pub fn wait(&self, delay: Duration) -> Result<()> {
        let start = Instant::now();
        while let Some(left) = delay.checked_sub(start.elapsed()) {
            self.check()?;
            std::thread::sleep(left.min(Duration::from_millis(65)));
        }
        self.check()
    }
}
pub struct Incoming {
    pub url: String,
    pub status: u16,
    pub mime: String,
    pub length: Option<u64>,
    pub tag: Option<String>,
    pub range: Option<String>,
    pub reader: Box<dyn Read + Send>,
}

fn http_error(code: u16) -> Problem {
    match code {
        401 | 403 | 404 | 410 => Problem::new(
            Kind::Expired,
            format!("资源已失效或暂不可访问（HTTP {code}），请重新识别"),
        ),
        429 => Problem::new(Kind::Limited, "请求过于频繁，请稍后在原作品页面重试"),
        416 => Problem::new(Kind::Range, "服务器不接受此断点"),
        408 | 500 | 502 | 503 | 504 => {
            Problem::new(Kind::Network, format!("视频服务暂时不可用（HTTP {code}）"))
        }
        _ => Problem::invalid(format!("资源响应异常（HTTP {code}）")),
    }
}

pub fn fetch(value: &str, start: Option<u64>, signal: &Signal) -> Result<Incoming> {
    #[cfg(feature = "ui-fixtures")]
    if crate::fixtures::web_mode() {
        signal.check()?;
        return crate::fixtures::media(value, start);
    }
    static CLIENT: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = CLIENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_secs(7))
            .timeout_read(Duration::from_secs(12))
            .timeout_write(Duration::from_secs(8))
            .build()
    });
    send_request(agent, value, start, signal, allowed)
}

fn send_request(
    agent: &ureq::Agent,
    value: &str,
    start: Option<u64>,
    signal: &Signal,
    permitted: impl Fn(&str) -> bool,
) -> Result<Incoming> {
    let mut url = Url::parse(value).map_err(|_| Problem::invalid("资源地址无效"))?;
    for _ in 0..=5 {
        signal.check()?;
        if !permitted(url.as_str()) {
            return Err(Problem::invalid("资源来源不受支持"));
        }
        let mut req = agent
            .get(url.as_str())
            .set("Referer", "https://www.douyin.com/")
            .set("User-Agent", UA)
            .set(
                "Accept",
                "video/mp4, image/*, application/octet-stream, */*",
            )
            .set("Accept-Encoding", "identity");
        if let Some(n) = start {
            req = req.set("Range", &format!("bytes={n}-"));
        }
        let reply = match req.call() {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, _)) => return Err(http_error(code)),
            Err(_) => return Err(Problem::network()),
        };
        match reply.status() {
            200 | 206 => {
                signal.check()?;
                if reply
                    .header("Content-Encoding")
                    .is_some_and(|e| !e.eq_ignore_ascii_case("identity"))
                {
                    return Err(Problem::invalid("服务器返回了意外的压缩数据"));
                }
                if reply.header("Transfer-Encoding").is_some()
                    && reply.header("Content-Length").is_some()
                {
                    return Err(Problem::invalid("服务器返回了冲突的文件长度"));
                }
                let length = reply
                    .header("Content-Length")
                    .map(|s| s.parse::<u64>())
                    .transpose()
                    .map_err(|_| Problem::invalid("服务器返回的长度无效"))?;
                return Ok(Incoming {
                    url: url.to_string(),
                    status: reply.status(),
                    mime: reply.content_type().to_ascii_lowercase(),
                    length,
                    tag: reply.header("ETag").map(str::to_owned),
                    range: reply.header("Content-Range").map(str::to_owned),
                    reader: reply.into_reader(),
                });
            }
            301 | 302 | 303 | 307 | 308 => {
                url = reply
                    .header("Location")
                    .and_then(|s| url.join(s).ok())
                    .ok_or_else(|| Problem::invalid("无效的跳转地址"))?
            }
            other => return Err(http_error(other)),
        }
    }
    Err(Problem::invalid("资源重定向次数过多"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_has_precedence_and_failures_are_actionable() {
        let s = Signal::default();
        s.pause();
        s.cancel();
        s.pause();
        assert_eq!(s.check().unwrap_err().kind, Kind::Cancelled);
        assert_eq!(http_error(403).action(), "重新识别");
        assert!(http_error(429).stop());
        assert_eq!(http_error(503).kind, Kind::Network);
        for bad in [
            "http://douyin.com/",
            "https://localhost/",
            "https://evil.test/",
        ] {
            assert!(fetch(bad, None, &Signal::default()).is_err());
        }
    }

    /// Drive the actual ureq transport over loopback. Only this test function
    /// knows the ephemeral listener. The release origin policy remains HTTPS.
    #[test]
    fn local_transport_checks_every_redirect_and_range_header() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let prefix = base.clone();
        let server = std::thread::spawn(move || {
            let mut received = Vec::new();
            for reply in [
                "HTTP/1.1 302 Found\r\nLocation: /piece\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nETag: \"same\"\r\nContent-Range: bytes 6-11/12\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef",
                "HTTP/1.1 302 Found\r\nLocation: https://example.invalid/blocked\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\n1234\r\n4\r\nftyp\r\n0\r\n\r\n",
            ]{
                let (mut stream,_)=listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut reader=BufReader::new(&stream);
                let mut headers=String::new();
                loop{
                    let mut line=String::new();reader.read_line(&mut line).unwrap();
                    if line=="\r\n" || line.is_empty(){break;}headers.push_str(&line);
                }
                received.push(headers.to_lowercase());
                stream.write_all(reply.as_bytes()).unwrap();stream.flush().unwrap();
            }
            received
        });
        let signal = Signal::default();
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout(Duration::from_secs(3))
            .build();
        let fetch = |path: &str, offset: Option<u64>| {
            send_request(&agent, &format!("{base}{path}"), offset, &signal, |url| {
                url.starts_with(&prefix)
            })
        };
        let mut first = fetch("start", Some(6)).unwrap();
        assert_eq!(first.url, format!("{base}piece"));
        assert_eq!(first.status, 206);
        assert_eq!(first.range.as_deref(), Some("bytes 6-11/12"));
        let mut bytes = Vec::new();
        first.reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"abcdef");
        assert!(matches!(
            fetch("blocked", None),
            Err(Problem {
                kind: Kind::Invalid,
                ..
            })
        ));
        assert!(matches!(
            fetch("limited", None),
            Err(Problem {
                kind: Kind::Limited,
                ..
            })
        ));
        let mut chunked = fetch("no-length", None).unwrap();
        assert!(chunked.length.is_none());
        bytes.clear();
        chunked.reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"1234ftyp");
        let captured = server.join().unwrap();
        assert_eq!(captured.len(), 5);
        assert!(captured[..2].iter().all(|s| s.contains("range: bytes=6-")));
        assert!(captured
            .iter()
            .all(|s| !s.contains("cookie:") && s.contains("accept-encoding: identity")));
    }
}

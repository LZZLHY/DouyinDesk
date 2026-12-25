//! Bound cover and gallery transfers. Decode only a downscaled thumbnail for
//! the desktop UI. Saved images keep their original bytes and actual format.
use crate::network::{self, Kind, Problem, Result, Signal};
use image::{ImageFormat, ImageReader, Limits};
use std::{
    io::{Cursor, Read},
    sync::Arc,
    time::Duration,
};

pub struct Picture {
    pub data: Vec<u8>,
    pub ext: &'static str,
}
fn reader(bytes: &[u8], preview: bool) -> Result<(ImageReader<Cursor<&[u8]>>, &'static str)> {
    let format = image::guess_format(bytes).map_err(|_| Problem::invalid("无法识别图片格式"))?;
    let ext = match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Png => "png",
        ImageFormat::WebP => "webp",
        ImageFormat::Gif => "gif",
        _ => return Err(Problem::invalid("不支持的图片格式")),
    };
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    let max = if preview { 6144 } else { 16384 };
    limits.max_image_width = Some(max);
    limits.max_image_height = Some(max);
    limits.max_alloc = Some(if preview {
        48 * 1024 * 1024
    } else {
        128 * 1024 * 1024
    });
    decoder.limits(limits);
    Ok((decoder, ext))
}

fn receive(
    mut reply: network::Incoming,
    signal: &Signal,
    preview: bool,
    limit: u32,
) -> Result<Picture> {
    let cap = if preview { 4_000_000u64 } else { 32_000_000 };
    if reply.status != 200
        || reply.length.is_some_and(|n| n > cap)
        || !(reply.mime.starts_with("image/") || reply.mime == "application/octet-stream")
    {
        return Err(Problem::invalid("未收到可用的图片资源"));
    }
    let mut data = Vec::with_capacity(reply.length.unwrap_or(32768) as usize);
    let mut buf = [0u8; 32768];
    let start = std::time::Instant::now();
    loop {
        signal.check()?;
        let n = reply
            .reader
            .read(&mut buf)
            .map_err(|_| Problem::network())?;
        if n == 0 {
            break;
        }
        if (data.len() + n) as u64 > cap {
            return Err(Problem::invalid("图片超过大小限制"));
        }
        data.extend_from_slice(&buf[..n]);
        if limit > 0 {
            let budget = Duration::from_secs_f64(data.len() as f64 / (limit as f64 * 1_000_000.));
            if let Some(left) = budget.checked_sub(start.elapsed()) {
                signal.wait(left)?;
            }
        }
    }
    if reply.length.is_some_and(|n| n != data.len() as u64) {
        return Err(Problem::network());
    }
    let (decoder, ext) = reader(&data, preview)?;
    if !preview {
        decoder
            .decode()
            .map_err(|_| Problem::invalid("图片损坏或尺寸过大"))?;
    }
    Ok(Picture { data, ext })
}

pub fn picture(urls: &[String], signal: &Signal, preview: bool, limit: u32) -> Result<Picture> {
    let mut last = Problem::invalid("此作品没有可用的封面或图片");
    // Mirrors come first. Retry a transient outage once; never loop on
    // verification, permission or rate-limit responses.
    let mut transient = false;
    for attempt in 0..=1 {
        if attempt == 1 {
            if !transient || preview {
                break;
            }
            signal.wait(Duration::from_millis(450))?;
        }
        for url in urls.iter().take(if preview { 2 } else { 5 }) {
            signal.check()?;
            match network::fetch(url, None, signal)
                .and_then(|res| receive(res, signal, preview, limit))
            {
                Ok(pic) => return Ok(pic),
                Err(e) if e.stop() => return Err(e),
                Err(e) => {
                    transient |= e.kind == Kind::Network;
                    last = e;
                }
            }
        }
    }
    if last.kind == Kind::Expired {
        last.message = "图片地址已过期，请重新识别作品".into();
    }
    Err(last)
}
pub fn thumbnail(urls: &[String], signal: &Signal) -> Option<Arc<gpui_kit::Image>> {
    let picture = picture(urls, signal, true, 0).ok()?;
    signal.check().ok()?;
    let mut input = reader(&picture.data, true).ok()?.0.decode().ok()?;
    if signal.check().is_err() {
        return None;
    }
    let mut output = Cursor::new(Vec::new());
    if input.width() > 160 || input.height() > 160 {
        input = input.thumbnail(160, 160);
    }
    input.write_to(&mut output, ImageFormat::Png).ok()?;
    Some(Arc::new(gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Png,
        output.into_inner(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response(bytes: &[u8]) -> network::Incoming {
        network::Incoming {
            url: String::new(),
            status: 200,
            mime: "image/png".into(),
            length: Some(bytes.len() as u64),
            range: None,
            tag: None,
            reader: Box::new(Cursor::new(bytes.to_vec())),
        }
    }
    #[test]
    fn sniffs_actual_format_and_rejects_invalid_data() {
        let s = Signal::default();
        let data = include_bytes!("../assets/icon.png");
        let pic = receive(response(data), &s, false, 0).unwrap();
        assert_eq!(pic.ext, "png");
        assert_eq!(pic.data, data);
        assert!(receive(response(&data[..36]), &s, false, 0).is_err());
        assert!(receive(response(b"<html>"), &s, false, 0).is_err());
        let mut huge = response(data);
        huge.length = Some(32_000_001);
        assert!(receive(huge, &s, false, 0).is_err());
    }
}

//! Inspect the process Windows actually launched. The app never changes
//! integrity labels, ACLs or the caller's access token.
use std::{ffi::OsString, mem::size_of, path::Path};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, IsValidSid,
        TokenIntegrityLevel, SECURITY_MAX_SID_SIZE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

/// TokenIntegrityLevel carries the label followed by the variable-length SID.
/// The structure gives the buffer native alignment even on a 64-bit target.
#[repr(C)]
struct LabelBuffer {
    label: TOKEN_MANDATORY_LABEL,
    storage: [u8; SECURITY_MAX_SID_SIZE as usize],
}

pub fn integrity_rid() -> Option<u32> {
    let mut buffer = LabelBuffer {
        label: TOKEN_MANDATORY_LABEL::default(),
        storage: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut token = HANDLE::default();
    let mut written = 0;
    // SAFETY: query our own process with TOKEN_QUERY only. The buffer remains
    // stationary until the SID has been validated and its last RID copied out.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let result = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(std::ptr::addr_of_mut!(buffer).cast()),
            size_of::<LabelBuffer>() as u32,
            &mut written,
        );
        let _ = CloseHandle(token);
        result.ok()?;
        if (written as usize) < size_of::<TOKEN_MANDATORY_LABEL>() {
            return None;
        }
        let sid = buffer.label.Label.Sid;
        if sid.0.is_null() || !IsValidSid(sid).as_bool() {
            return None;
        }
        let last = (*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, last as u32))
    }
}

pub fn low() -> bool {
    static LOW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOW.get_or_init(|| integrity_rid().is_some_and(|rid| rid < 0x2000))
}

pub const LOW_MESSAGE: &str =
    "程序以低完整性运行，Windows 可能拒绝写入普通文件夹。请从独立发行目录启动 DouyinDesk。";

// Release checks run before GPUI/WebView initialization. No user profile,
// settings, clipboard, network or browser session is opened.
fn status(rid: Option<u32>) -> i32 {
    match rid {
        None => 21,
        Some(0..=0x1fff) => 20,
        Some(0x2000..=0x2fff) => 0,
        Some(_) => 22,
    }
}

pub fn diagnostic(mut args: impl Iterator<Item = OsString>) -> Option<i32> {
    let mode = args.next()?;
    if mode == "--check-integrity" {
        return Some(if args.next().is_some() {
            2
        } else {
            status(integrity_rid())
        });
    }
    if mode == "--check-video" {
        let Some(path) = args.next() else {
            return Some(2);
        };
        let path = Path::new(&path);
        if args.next().is_some() || !path.is_absolute() {
            return Some(2);
        }
        return Some(
            match std::fs::File::open(path).and_then(|mut f| crate::media::inspect(&mut f)) {
                Ok(Ok(_)) => 0,
                Ok(Err(_)) => 30,
                Err(_) => 31,
            },
        );
    }
    if mode != "--check-download-dir" {
        return None;
    }
    let Some(dir) = args.next() else {
        return Some(2);
    };
    if args.next().is_some() || !Path::new(&dir).is_absolute() {
        return Some(2);
    }
    let result = crate::download::check_save_path(Path::new(&dir));
    Some(match result {
        Ok(()) => 0,
        Err(error) => error.raw_os_error().unwrap_or(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deployment_requires_normal_desktop_permissions() {
        assert_eq!(status(Some(0x1000)), 20);
        assert_eq!(status(Some(0)), 20);
        assert_eq!(status(Some(0x2000)), 0);
        assert_eq!(status(Some(0x2100)), 0);
        assert_eq!(status(Some(0x3000)), 22);
        assert_eq!(status(None), 21);
        assert!(integrity_rid().is_some());
    }

    #[test]
    fn invalid_check_arguments_never_start_the_app() {
        for args in [
            vec!["--check-video"],
            vec!["--check-video", "relative"],
            vec!["--check-download-dir"],
            vec!["--check-download-dir", "relative"],
            vec!["--check-integrity", "extra"],
        ] {
            assert_eq!(diagnostic(args.into_iter().map(OsString::from)), Some(2));
        }
        assert_eq!(diagnostic(std::iter::empty()), None);
    }
}

//! User-initiated Explorer file copy. The Shell supplies the file formats,
//! so copying large videos never reads their payload into the clipboard.
use std::path::Path;
use windows::{
    core::{Result, HSTRING},
    Win32::{
        System::{
            Com::IDataObject,
            Ole::{OleFlushClipboard, OleInitialize, OleSetClipboard, OleUninitialize},
        },
        UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName},
    },
};

fn with_file(path: &Path, use_item: impl FnOnce(&IDataObject) -> Result<()>) -> Result<()> {
    struct Ole;
    impl Drop for Ole {
        fn drop(&mut self) {
            // SAFETY: guard is created after OleInitialize succeeds on this thread.
            unsafe { OleUninitialize() }
        }
    }
    // SAFETY: all COM references stay in this apartment and drop before the guard.
    unsafe {
        OleInitialize(None)?;
        let _ole = Ole;
        let file: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        let data: IDataObject = file.BindToHandler(None, &BHID_DataObject)?;
        use_item(&data)
    }
}

pub fn copy(path: &Path) -> Result<()> {
    with_file(path, |data| {
        // SAFETY: the OS holds a reference until all formats have been flushed.
        unsafe {
            OleSetClipboard(data)?;
            OleFlushClipboard()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::{
        Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
        Ole::CF_HDROP,
    };

    #[test]
    fn shell_provides_file_transfer_without_touching_the_user_clipboard() {
        let dir = crate::test_dir();
        let path = dir.path().join("本地 视频.mp4");
        std::fs::write(&path, b"file").unwrap();
        with_file(&path, |data| {
            let format = FORMATETC {
                cfFormat: CF_HDROP.0,
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
                ..Default::default()
            };
            // SAFETY: query the local object only, with a valid FORMATETC.
            unsafe { data.QueryGetData(&format).ok() }
        })
        .unwrap();
    }
}

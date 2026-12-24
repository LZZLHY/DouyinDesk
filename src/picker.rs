//! Native Windows single-folder chooser. The app owns its initial directory,
//! so a generic Documents default cannot silently replace the last selection.
use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    core::{HRESULT, HSTRING},
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{
            FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
            FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST,
            FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
        },
    },
};

type Selection = Result<Option<PathBuf>, String>;

pub struct Owner {
    handle: Option<isize>,
    showing: bool,
}

impl Owner {
    pub fn new(window: &Window) -> Self {
        let handle = HasWindowHandle::window_handle(window)
            .ok()
            .and_then(|handle| match handle.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            });
        Self {
            handle,
            showing: false,
        }
    }

    pub fn showing(&self) -> bool {
        self.showing
    }

    pub fn finished(&mut self) {
        self.showing = false;
    }

    pub fn open(
        &mut self,
        current: Option<PathBuf>,
        app_folder: PathBuf,
        download: bool,
    ) -> smol::channel::Receiver<Selection> {
        let (tx, rx) = smol::channel::bounded(1);
        let handle = self.handle;
        self.showing = true;
        // A modal Windows dialog sends messages back to its owner. Keep the
        // GPUI thread pumping and prevent the owner from closing until completion.
        let _ = std::thread::Builder::new()
            .name("folder-picker".into())
            .spawn(move || {
                let initial = current
                    .into_iter()
                    .chain([app_folder])
                    .chain(dirs::download_dir())
                    .find(|p| p.is_absolute() && p.is_dir());
                let result = show(handle, initial, download).map_err(|e| {
                    format!("无法选择此位置（0x{:08X}），请粘贴文件夹路径", e.code().0)
                });
                let _ = tx.send_blocking(result);
            });
        rx
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: only constructed after successful initialization on this STA.
        unsafe { CoUninitialize() }
    }
}

fn show(
    handle: Option<isize>,
    initial: Option<PathBuf>,
    download: bool,
) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: create, use and release the COM objects on one dedicated STA thread.
    // The only window handle is the parent retained by AppView while the dialog runs.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            FOS_PICKFOLDERS
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST
                | FOS_NOCHANGEDIR
                | FOS_DONTADDTORECENT,
        )?;
        dialog.SetTitle(&HSTRING::from("选择视频保存位置"))?;
        dialog.SetOkButtonLabel(&HSTRING::from(if download {
            "选择文件夹并下载"
        } else {
            "设为下载目录"
        }))?;
        if let Some(path) = initial {
            let folder: windows::core::Result<IShellItem> =
                SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None);
            if let Ok(folder) = folder {
                // A disconnected drive should not prevent the user choosing a new one.
                let _ = dialog.SetFolder(&folder);
            }
        }
        if let Err(error) = dialog.Show(handle.map(|h| HWND(h as *mut _))) {
            if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Ok(None);
            }
            return Err(error);
        }
        // A single-selection dialog has one result. GetFolder would instead
        // yield the folder being viewed, which can be the selected item's parent.
        let selection = dialog.GetResult()?;
        let raw = selection.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(Some(path.into()))
    }
}

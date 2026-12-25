<p align="center">
  <a href="README.md" lang="zh-CN">简体中文</a> &nbsp;·&nbsp; <strong>English</strong>
</p>

<h1 align="center">
  <img src="assets/readme/banner.webp" width="100%" alt="DouyinDesk · Douyin video downloader for Windows">
</h1>

<p align="center">
  <strong>Browse Douyin on Windows and save the video you're watching as an MP4.</strong><br>
  Open a link, paste a full share message, or sign in and browse inside the app.
</p>

<p align="center">
  <a href="https://github.com/LZZLHY/DouyinDesk/releases/latest/download/DouyinDesk.exe"><img src="assets/readme/download.svg" width="304" alt="Download DouyinDesk.exe for Windows x64"></a>
</p>

<p align="center">
  <a href="https://github.com/LZZLHY/DouyinDesk/releases/latest">Releases</a> &nbsp;·&nbsp;
  <a href="https://github.com/LZZLHY/DouyinDesk/releases/latest/download/DouyinDesk.exe.sha256">SHA-256</a> &nbsp;·&nbsp;
  <a href="#build-from-source">Build</a> &nbsp;·&nbsp;
  <a href="https://github.com/LZZLHY/DouyinDesk/issues">Issues</a>
</p>

## Save your first video

Run [DouyinDesk.exe](https://github.com/LZZLHY/DouyinDesk/releases/latest/download/DouyinDesk.exe) on **Windows 10 or 11 (x64)**. The built-in browser requires the [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). You don't need Python, Node.js, or FFmpeg to run the app.

<img src="assets/readme/toolbar.png" width="100%" alt="DouyinDesk toolbar with the address bar, Download current video, Downloads, and Settings, from left to right">

The app's controls are in Simplified Chinese. The labels below match the toolbar.

1. **Open a video.** Press <kbd>Ctrl</kbd> + <kbd>L</kbd>, paste a Douyin link or share message, and press <kbd>Enter</kbd>.
2. **Check what's playing.** Once the video starts, click **下载当前视频** (Download current video). If the button says **打开链接** (Open link), click it first to load the post.
3. **Choose a folder.** DouyinDesk remembers your first selection. When the download finishes, open **下载列表** (Downloads) and click **定位文件** (Show in Explorer).

> Only download videos you own or have permission to save. Follow Douyin's rules and respect creators' rights and privacy.

## Downloads and video quality

| Task | How to do it |
| --- | --- |
| Use your Windows Downloads folder | Open **设置与账号** (Settings and account) and select **使用系统下载目录**. This also works if you moved Downloads to another drive. |
| Pick a different folder | Click **更改目录** (Change folder) in the bottom bar or paste an existing folder path in Settings. Active and queued downloads keep their original destination. |
| Manage multiple videos | Open **下载列表** to check speeds, cancel, or retry. Up to **3** videos download at once, with **12** active and queued jobs in total. |
| Copy a saved video | Click **复制文件** (Copy file), open the destination folder in Explorer, and press <kbd>Ctrl</kbd> + <kbd>V</kbd>. |

**What quality will I get?** DouyinDesk prioritizes resolution, then bitrate, among the MP4 streams available on the page. It saves the file without re-encoding. Douyin may only offer a transcoded version, so the result can differ from the original upload. The app skips streams marked as video-only DASH and doesn't merge separate audio tracks.

<details>
<summary><strong>Supported links, filenames, and queue limits</strong></summary>

- Paste a Douyin video URL, a link containing `modal_id`, a `v.douyin.com` short link, or a share message that contains a link. The clipboard icon pastes and opens the link. Press <kbd>Esc</kbd> to discard edits in the address bar.
- DouyinDesk supports playable video posts. Photo posts, live streams, paid content, bulk collection, and automatic tracking of new uploads are outside its scope.
- The limit is **8 GiB per video**. The downloader checks the MP4 header and verifies the file size when the server supplies a length. Files normally follow the pattern `Creator - Title [Post ID].mp4`. Duplicate names get a numeric suffix to preserve existing files.
- The same video can't enter the active queue twice. The list holds up to 30 entries for the current session and resets on exit. **清除记录** (Clear history) keeps downloaded files and unfinished jobs. Cancellation cleans up the temporary file once the current network operation returns.

</details>

## Frequently asked questions

<details>
<summary><strong>How can I verify the EXE?</strong></summary>

The current Windows build is unsigned. Download the EXE and its matching `DouyinDesk.exe.sha256` from the same [GitHub release](https://github.com/LZZLHY/DouyinDesk/releases/latest). Open PowerShell in the download folder, run the following command, and compare the hash with the checksum file.

```powershell
Get-FileHash .\DouyinDesk.exe -Algorithm SHA256
```

</details>

<details>
<summary><strong>Do I need to import cookies? Where is my session stored?</strong></summary>

Sign in, switch accounts, or sign out on the embedded Douyin website. WebView2 keeps your session on this PC, so you don't need to import cookies. If your session expires, follow the verification steps on the page.

The default data folder is `%LOCALAPPDATA%\DouyinDesk`. If an earlier installation used `DouyinDeskData` beside the EXE and the default location has no existing profile, the app keeps using that fallback.

- `settings.json` stores only the download folder. `WebView2\` may contain cookies, cached files, and browsing history.
- The desktop toolbar reads the clipboard when you choose to paste. **复制文件** puts the selected file on the clipboard.
- Keep the data folder private. Remove login QR codes, cookies, signed media links, and personal paths from bug reports.

</details>

<details>
<summary><strong>What if the app can't find, download, or play a video?</strong></summary>

Open a single video and make sure it plays before clicking **下载当前视频**. If the media link has expired, refresh the page and start a new download. Some videos require a player with HEVC support.

If the problem persists, [open an issue](https://github.com/LZZLHY/DouyinDesk/issues) with your Windows and DouyinDesk versions, the type of link, steps to reproduce the problem, and the exact error message.

</details>

<details>
<summary><strong>What does “Access denied” (error 5) or “Low integrity” mean?</strong></summary>

Check the full path shown in Settings. Pick a writable folder or click **使用此位置并继续下载** (Use this location and continue) to save the pending video. Cancelling leaves your previous setting intact. If only the settings file fails to save, the chosen folder still works for this session.

If the app reports low integrity, launch the EXE from its separate release folder. Windows restricts low-integrity processes from writing to normal user folders. See [Microsoft's integrity control guide](https://learn.microsoft.com/en-us/windows/win32/secauthz/mandatory-integrity-control). You don't need to weaken folder permissions or run the app as administrator.

</details>

## Build from source

The desktop UI and download engine use Rust. WebView2 renders the embedded site. Install the Rust MSVC toolchain, Visual Studio's Desktop development with C++ workload, the Windows SDK, and CMake. Run the following commands in a non-elevated PowerShell session.

```powershell
git clone https://github.com/LZZLHY/DouyinDesk.git
cd DouyinDesk
.\build.bat
```

The script prints the verified EXE path and SHA-256. By default, the release goes to `%LOCALAPPDATA%\DouyinDeskBuilds\<version>\`.

<details>
<summary><strong>Build options, development checks, and offline diagnostics</strong></summary>

The [build script](build.bat) uses `vswhere` to locate Visual Studio. It builds with locked dependencies and a static C runtime. The [packaging tool](tools/package.rs) checks hashes and the integrity level of both the staged and final processes. It only replaces a previous release with a matching checksum file and leaves folder permissions unchanged.

| Environment variable | Purpose |
| --- | --- |
| `DOUYIN_DESK_RELEASE_DIR` | Set a release folder separate from the source and build cache. |
| `CARGO_TARGET_DIR` | Set the build cache. Running the script without arguments defaults to `%LOCALAPPDATA%\DouyinDeskBuilds\target`. |
| `DOUYIN_DESK_DATA_DIR` | Isolate local settings and the WebView2 profile. |
| `DOUYIN_DESK_DOWNLOAD_DIR` | Override the saved download location at startup. |
| `DOUYIN_DESK_CDP_PORT` | Enable browser debugging. Leave it off except when using an isolated test profile. |

You can also build in an MSVC developer shell. Version 0.2.2 was built with Rust 1.101.0.

```powershell
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --bin DouyinDesk --release --locked --target x86_64-pc-windows-msvc
cargo run --example package --release --locked --target x86_64-pc-windows-msvc
```

**Development checks** include Rust tests, offline browser-script tests with Node.js, and a third-party notice check with Python. After changing dependencies, run `python tools/notices.py` to regenerate the list and review the new notices.

```powershell
cargo fmt --check
.\build.bat clippy --release --locked --all-targets -- -D warnings
.\build.bat test --release --locked --all-targets
node --test tests/inject.cjs
python tools/notices.py --check
```

**Offline diagnostics** run without opening the site, loading your profile, or changing download preferences. Run these from the EXE's folder and replace the example path with an existing directory.

```powershell
$exe = (Resolve-Path .\DouyinDesk.exe).Path
(Start-Process -FilePath $exe -ArgumentList '--check-integrity' -Wait -PassThru -WindowStyle Hidden).ExitCode
(Start-Process -FilePath $exe -ArgumentList '--check-download-dir "D:\My Videos"' -Wait -PassThru -WindowStyle Hidden).ExitCode
```

The first check returns 0 for medium integrity, 20 for lower integrity, 21 if the level is unavailable, or 22 for higher privileges. The second creates, writes, renames, and removes a temporary file. It returns 0 on success.

</details>

## License and credits

Thanks to [JoeanAmier and the DouK-Downloader V5.8 contributors](https://github.com/JoeanAmier/TikTokDownloader/releases/tag/5.8) for inspiring the share-link workflow and video quality selection. DouyinDesk is an independently maintained Rust desktop app. It neither bundles nor calls the upstream Python program and has no official affiliation with Douyin, ByteDance, or the upstream authors.

DouyinDesk is available under the [GNU GPL v3.0](LICENSE) without warranty. GPUI, GPUI Kit, Wry, WebView2, Lucide, ureq, and other components retain their respective licenses. See the [third-party credits](THIRD_PARTY_NOTICES.md) and [full dependency and license list](THIRD_PARTY_LICENSES.txt), also available offline under **设置与账号 → 开源许可** (Settings and account → Open-source licenses).

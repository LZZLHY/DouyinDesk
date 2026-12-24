<p align="center"><img src="assets/icon.png" width="80" height="80" alt="DouyinDesk 图标"></p>

# DouyinDesk · 抖音原画下载器

在 Windows 上打开抖音网页，登录、浏览，再把有权保存的当前视频下载到自己选择的文件夹。桌面界面和下载引擎使用 Rust，网页由系统的 WebView2 显示。

**Windows 10/11 x64** · **GPL-3.0-only** · **0.2.1** · [源码构建](#从源码构建) · [第三方项目与许可](THIRD_PARTY_NOTICES.md)

## 使用

1. 启动 `DouyinDesk.exe`。需要登录时，在网页中使用抖音提供的登录方式。登录状态由本机 WebView2 配置保存，平台要求重新验证时按页面提示操作。
2. 在顶部输入抖音网址，或粘贴整段分享文案并按 **Enter**。支持作品页、带 `modal_id` 的链接、`v.douyin.com` 短链以及抖音站内浏览。地址栏右侧的剪贴板按钮会读取一次剪贴板并打开链接。
3. 确认目标视频开始播放，点击 **下载当前视频**。首次下载会打开系统文件夹选择器，确认后记住位置。取消选择不会启动下载，也不会改动原设置。
4. 底部可以打开或更改目录。**下载列表** 中可以查看进度、取消、重试、复制或定位文件。更改目录只影响新建任务，已排队或下载中的任务保留原目录。

| 操作 | 效果 |
| --- | --- |
| Ctrl + L | 定位并选中地址栏 |
| Enter | 打开输入的链接 |
| Esc | 在地址栏中放弃编辑并返回当前页 |
| 设置与账号 | 查看完整保存路径、登录说明、源码和离线开源许可 |
| 清除记录 | 清理已结束任务的显示记录，保留本地文件 |

同时最多运行 3 个任务，含排队最多 12 个。重复点击同一正在下载的作品会提示已有任务。列表在本次运行内最多保留 30 条记录，退出后清空。中途取消会在当前网络读写返回后清理临时文件。

## 选择保存位置

在 **设置与账号** 中可通过 Windows 文件夹选择器更改位置，或直接粘贴现有文件夹的完整路径后按 **Enter**。从资源管理器复制的带引号路径也可以使用。选择器会优先打开上次的目录，然后尝试程序旁已有的 `downloads` 和系统下载目录。

- 如遇到 **Windows 拒绝此应用写入（错误 5）**，请核对面板中的实际路径。你可以重新选择、直接输入其他路径，或确认建议位置。选择 **使用此位置并继续下载** 会接着保存刚才的视频，无需重新识别。
- 想把文件放到另一个位置时，打开下载列表，点击 **复制文件**，然后在资源管理器中打开目标文件夹，按 **Ctrl + V**。这是系统文件复制操作，只会在你点击时更新剪贴板。
- 只有在你确认位置且程序实际写入检查通过后才会更新目录。无法写入设置文件时，当前会话仍可下载，程序会提示位置未能记住。不会自行修改 Windows 文件夹权限。

## 画质与支持范围

- 只处理可正常访问的视频作品。图文、直播、付费内容、合集批量采集和自动追更暂不支持。请仅下载自己发布或取得授权的作品，遵守平台规则并尊重隐私和著作权。
- “原画”指在网页提供的可用 MP4 候选中，按分辨率和码率等条件优先选择较高画质。平台可能仅提供转码版本，无法保证与上传源文件相同。程序不转码、不合并音视频轨道，跳过已标记的 DASH 纯视频流。
- 下载文件上限为 8 GiB。写入时检查 MP4 文件头，服务器提供长度时也核对长度。文件名一般为 `作者 - 标题 [作品ID].mp4`，同名顺延编号，已有文件保持原样。
- 平台网页结构和媒体链接可能变化。识别失败时请先点开单个作品，确认播放后再试。链接过期时刷新页面并重新点击下载。HEVC 文件需要支持该编码的播放器。

## 从源码构建

使用 Windows x64、Rust MSVC 工具链、Visual Studio 的 C++ 桌面开发工具及 Windows SDK、CMake。本项目在 Rust 1.101.0 上构建。运行程序需要 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。

```powershell
git clone https://github.com/LZZLHY/DouyinDesk.git
cd DouyinDesk
.\build.bat
```

脚本通过 Visual Studio Installer 的 `vswhere` 查找编译环境，使用锁定依赖和静态 C 运行库构建。产物在 `target\x86_64-pc-windows-msvc\release\DouyinDesk.exe`。只需复制该 EXE，无需另装 DouK、Python、Node.js、FFmpeg 或在旁边放置前端资源。

已有 MSVC 开发终端时也可以直接构建。

```powershell
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --locked --target x86_64-pc-windows-msvc
```

### 开发检查

```powershell
cargo fmt --check
.\build.bat clippy --release --locked --all-targets -- -D warnings
.\build.bat test --release --locked
node --test tests/inject.cjs
python tools/notices.py --check
```

Node.js 仅用于运行离线网页脚本测试。Python 仅用于生成和检查第三方清单，使用标准库。变更依赖后运行 `python tools/notices.py`，再检查新增组件的许可和版权声明。

## 数据与隐私

- 使用现有的 `%LOCALAPPDATA%\DouyinDesk` 数据目录。若本机已有程序旁的 `DouyinDeskData` 备用配置且主目录没有旧配置，则继续使用备用配置。不要将整个数据目录打包分享。
- `WebView2\` 由浏览器引擎维护，可能包含登录 Cookie、缓存及浏览记录。`settings.json` 仅保存下载目录。程序不要求导入 Cookie，不把登录凭据写入设置。请在抖音网页内退出或切换账号。
- 只有用户明确触发粘贴操作时，桌面工具栏才读取剪贴板。视频从网页提供的媒体地址直接下载。请勿在问题反馈中附上登录二维码、Cookie、带签名的媒体链接或个人数据目录。
- 可用 `DOUYIN_DESK_DATA_DIR` 指定独立数据目录，用 `DOUYIN_DESK_DOWNLOAD_DIR` 设置启动时的下载位置。后者优先于已保存的目录。默认不启用远程调试。开发用 `DOUYIN_DESK_CDP_PORT` 会暴露网页调试接口，只应配合隔离的测试配置使用。

## 开源许可与致谢

本项目参考 [JoeanAmier / DouK-Downloader V5.8](https://github.com/JoeanAmier/TikTokDownloader/releases/tag/5.8) 的分享链接下载和高画质选择体验。感谢原作者与贡献者。DouyinDesk 是独立维护的 Rust 桌面实现，不捆绑或调用上游 Python 程序，与抖音、字节跳动和上游作者无官方隶属关系。

本项目按 [GNU GPL v3.0](LICENSE) 开源，不提供担保。使用的 GPUI、GPUI Kit、Wry、WebView2、Lucide、ureq 等项目各有其许可。请参阅[项目来源与第三方声明](THIRD_PARTY_NOTICES.md)和[完整依赖及许可文本](THIRD_PARTY_LICENSES.txt)。

<p align="center">
  <strong>简体中文</strong> &nbsp;·&nbsp; <a href="README.en.md" lang="en">English</a>
</p>

<h1 align="center">
  <img src="assets/readme/banner.webp" width="100%" alt="DouyinDesk · Windows 抖音视频下载器">
</h1>

<p align="center">
  <strong>在 Windows 上浏览抖音，保存 MP4 视频。</strong><br>
  支持分享链接、网页登录和自选文件夹。
</p>

<p align="center">
  <a href="https://github.com/LZZLHY/DouyinDesk/releases/latest/download/DouyinDesk.exe"><img src="assets/readme/download.svg" width="304" alt="下载 DouyinDesk.exe · Windows x64"></a>
</p>

<p align="center">
  <a href="https://github.com/LZZLHY/DouyinDesk/releases/latest">版本说明</a> &nbsp;·&nbsp;
  <a href="https://github.com/LZZLHY/DouyinDesk/releases/latest/download/DouyinDesk.exe.sha256">SHA-256</a> &nbsp;·&nbsp;
  <a href="#从源码构建">构建</a> &nbsp;·&nbsp;
  <a href="https://github.com/LZZLHY/DouyinDesk/issues">问题反馈</a>
</p>

> [**v0.3.2 发行说明**](https://github.com/LZZLHY/DouyinDesk/releases/tag/v0.3.2) · 支持直接保存推荐页中的当前作品，默认窗口加宽至 1600 × 900。

## 保存第一个视频

在 **Windows 10 / 11 x64** 上双击 [DouyinDesk.exe](https://github.com/LZZLHY/DouyinDesk/releases/latest/download/DouyinDesk.exe) 即可运行。网页功能需要 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)，无需另装 Python、Node.js 或 FFmpeg。


1. **打开作品。** 按 <kbd>Ctrl</kbd> + <kbd>L</kbd> 选中地址栏，粘贴抖音链接或整段分享文案，按 <kbd>Enter</kbd> 打开。
2. **确认视频。** 在推荐页停在要保存的作品上，核对底栏标题，点击 **下载当前视频**。视频暂停时也可以操作。若按钮显示 **打开链接**，先点它进入作品页。
3. **选择文件夹。** DouyinDesk 会记住首次选择的位置。保存完成后，点 **下载列表 → 定位文件** 查看视频。

> 仅下载自己发布或已获授权的作品。请遵守平台规则，尊重作者的版权和隐私。

## 下载与画质

| 常用操作 | 操作方法 |
| --- | --- |
| 系统下载目录 | 进入 **设置与账号 → 使用系统下载目录**。即使下载文件夹已移到其他盘，也会跟随系统设置。 |
| 自选文件夹 | 点击底部的 **更改目录**，或在设置里粘贴已有文件夹的完整路径。已排队和下载中的任务仍用原目录。 |
| 指定画质 | 点下载按钮右侧的箭头，或按 **Ctrl + Shift + D**。点选整行即可下载该规格。 |
| 导入作品 | 打开 **下载列表 → 导入**，粘贴链接、分享文案或拖入 UTF-8 TXT。预览并去重后再点导入。 |
| 管理任务 | 按 **Ctrl + J** 搜索、筛选、暂停、继续、取消或重试。等待项可调到队首。点信息图标查看路径和媒体规格。 |
| 文件命名 | 在 **设置与账号 → 文件** 选择预设或追加字段。查看预览后按 **Enter** 或点 **应用模板**。可按作者分目录。 |
| 图集与附加内容 | 图集按顺序放入独立文件夹。封面、文案 TXT 和作品信息 JSON 可单独保存或随作品保存。 |
| 复制视频 | 点击 **复制文件**，在资源管理器中打开目标文件夹，按 <kbd>Ctrl</kbd> + <kbd>V</kbd>。 |

**“原画”指什么？** 默认优先选择网页提供的高分辨率、高帧率完整 MP4，直接保存，无需转码。平台可能只提供转码文件。程序跳过已标记的纯视频 DASH，不合并独立音轨。保存前检查容器索引、样本范围、轨道、编码、时长和分辨率。结构检查无法代替逐帧解码。

**如果首选资源不可用会怎样？** 自动选择时，程序会尝试其他来源，实际画质下降时会提示。可在下载设置中禁止自动降低分辨率或帧率，或改用兼容优先、节省空间和每次询问。手动点选某一规格时，会核对能验证的分辨率、帧率和编码。

<details>
<summary><strong>支持的链接、文件命名与队列限制</strong></summary>

- 支持抖音作品页、带 `modal_id` 的链接、`v.douyin.com` 短链和含链接的分享文案。地址栏右侧的剪贴板按钮可以粘贴并打开链接。按 <kbd>Esc</kbd> 可放弃地址栏编辑。
- 可保存正常访问的视频和每组最多 60 张的图集。不支持直播、付费内容、账号采集或自动追更。
- 单个视频上限为 **8 GiB**。程序会检查 MP4 文件头，服务器提供文件长度时也会核对长度。文件通常命名为 `作者 - 标题 [作品ID].mp4`，重名时自动编号，保留已有文件。
- 一次最多导入 **100** 个不同的作品链接，文本上限 256 KiB。遇到验证或限流时暂停。程序使用当前网页依次打开链接，退出后不保留未处理的链接。
- 并行数可设为 1～5，默认 3。传输中、排队和已暂停任务共占 12 个位置。队列满时暂缓打开后续链接，空出位置后继续。
- 下载列表最多保留 300 条任务。重复保存前检查本地文件大小，图集还会检查图片序号和合计大小。已移走的文件可以重新下载。同名文件自动编号。移除记录会保留已保存的文件。
- 默认保留未完成任务。重启后点击继续，会重新识别原作品。服务器支持分段传输，且强 ETag、资源和已写入的内容均能核对时，视频可从断点续传。其余情况从头下载。图集按顺序核对已完成图片，链接变化时可能需要重下。取消会清理任务持有的临时文件。

</details>

## 常见问题

<details>
<summary><strong>如何校验下载的 EXE？</strong></summary>

当前版本未进行 Windows 代码签名。请从 [GitHub Releases](https://github.com/LZZLHY/DouyinDesk/releases/latest) 获取程序和同一版本的 `DouyinDesk.exe.sha256`，在下载目录打开 PowerShell，运行以下命令并比对哈希值。

```powershell
Get-FileHash .\DouyinDesk.exe -Algorithm SHA256
```

</details>

<details>
<summary><strong>需要导入 Cookie 吗？登录状态保存在哪里？</strong></summary>

在内置抖音网页中登录、切换或退出账号即可，无需手动导入 Cookie。WebView2 在本机保留登录状态。会话过期时，请按页面提示重新验证。

默认数据目录为 `%LOCALAPPDATA%\DouyinDesk`。如果已有程序旁的 `DouyinDeskData` 备用配置，且默认目录没有旧配置，程序会继续使用备用配置。

- `settings.json` 只记录下载目录。`WebView2\` 可能包含登录 Cookie、缓存和浏览记录。
- `library-v1.json` 存放偏好和下载记录，`checkpoints` 存放恢复信息。记录可能含标题、作者和本机路径。可在 **通用** 中关闭下载历史，在 **下载** 中关闭退出保留。使用 `DouyinDesk.exe --portable` 可在程序旁创建独立的 `DouyinDeskPortable` 配置。
- 桌面工具栏仅在你主动粘贴时读取剪贴板。点击 **复制文件** 会把所选文件放入剪贴板。
- 不要分享整个数据目录。反馈问题时请隐去登录二维码、Cookie、带签名的媒体链接和个人路径。

</details>

<details>
<summary><strong>无法识别视频、下载失败或文件无法播放怎么办？</strong></summary>

推荐页的网址通常不会随视频切换。底栏显示 **已定位当前作品** 时，点击下载会打开同一条作品的详情，核对编号后继续原操作。若画面正在切换、编号冲突或无法确认当前作品，程序会停止。等画面停稳后再试，也可把作品的分享链接粘贴到地址栏。

如果媒体地址已过期，请刷新网页后重新下载。部分视频使用 HEVC 编码，需要支持该格式的播放器。

若网页中断，可点 **恢复网页**，已经加入队列的下载仍由本机独立处理。反复黑屏或闪退时，可在 **设置与账号 → 通用** 启用 **网页兼容模式**，关闭所有窗口再打开。也可用 `DouyinDesk.exe --software-rendering` 单次启动。该模式只向 WebView2 请求软件渲染，可能增加播放视频时的 CPU 占用。默认模式保持不变。

如果问题持续，请在设置与账号中的关于与诊断复制脱敏报告，再在 [Issues](https://github.com/LZZLHY/DouyinDesk/issues) 中提供 Windows 版本、DouyinDesk 版本、链接类型、复现步骤和错误提示原文。

</details>

<details>
<summary><strong>遇到“拒绝写入（错误 5）”或“低完整性”怎么办？</strong></summary>

先核对面板中的完整路径。选择可写的文件夹，或点击 **使用此位置并继续下载**，即可继续保存刚才的作品。取消选择不会更改原设置。若仅设置文件写入失败，本次运行仍可使用所选位置。

如果出现低完整性提示，请从独立发行目录启动程序。Windows 会限制低完整性进程写入普通用户目录，详见[微软的完整性控制说明](https://learn.microsoft.com/zh-cn/windows/win32/secauthz/mandatory-integrity-control)。无需降低目录权限或以管理员身份运行。

</details>

## 从源码构建

桌面界面和下载引擎使用 Rust，内置网页由 WebView2 显示。准备好 Rust MSVC 工具链、Visual Studio 的 C++ 桌面开发工具、Windows SDK 和 CMake，在普通权限的 PowerShell 终端中运行以下命令。

```powershell
git clone https://github.com/LZZLHY/DouyinDesk.git
cd DouyinDesk
.\build.bat
```

脚本会输出已验证的 EXE 路径和 SHA-256。默认发行目录为 `%LOCALAPPDATA%\DouyinDeskBuilds\<版本号>\`。

<details>
<summary><strong>构建参数、开发检查与离线诊断</strong></summary>

[构建脚本](build.bat) 通过 `vswhere` 查找 Visual Studio，使用锁定依赖和静态 C 运行库。[打包工具](tools/package.rs) 核对文件哈希及候选程序、最终程序的进程完整性。它只更新带匹配校验文件的已有版本，不修改目录权限。

| 环境变量 | 用途 |
| --- | --- |
| `DOUYIN_DESK_RELEASE_DIR` | 指定独立于源码和编译缓存的发行目录。 |
| `CARGO_TARGET_DIR` | 指定编译缓存。无参数构建默认使用 `%LOCALAPPDATA%\DouyinDeskBuilds\target`。 |
| `DOUYIN_DESK_DATA_DIR` | 指定独立的本机配置和 WebView2 数据目录。 |
| `DOUYIN_DESK_DOWNLOAD_DIR` | 指定启动时的下载目录，优先于已保存的设置。 |
| `DOUYIN_DESK_CDP_PORT` | 启用网页调试接口，默认关闭。仅在隔离的测试配置中使用。 |

已有 MSVC 开发终端时也可以直接构建。0.3.2 使用 Rust 1.101.0 构建。项目提供 Windows 离线回归测试，覆盖网页识别、MP4 轨道、断点续传、文件命名、历史记录、图集和发行打包。

```powershell
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --bin DouyinDesk --release --locked --target x86_64-pc-windows-msvc
cargo run --example package --release --locked --target x86_64-pc-windows-msvc
```

**开发检查**包括 Rust 测试、Node.js 离线网页脚本测试和 Python 第三方许可清单检查。更改依赖后请运行 `python tools/notices.py` 重新生成清单，并核对新增声明。

```powershell
cargo fmt --check
.\build.bat clippy --release --locked --all-targets --all-features -- -D warnings
.\build.bat test --release --locked --all-targets
node --test tests/inject.cjs
python tools/notices.py --check
```

**离线诊断**不启动网页、不加载账号，也不改变下载偏好。请在 EXE 所在目录运行，将示例文件夹替换为实际存在的路径。

```powershell
$exe = (Resolve-Path .\DouyinDesk.exe).Path
(Start-Process -FilePath $exe -ArgumentList '--check-integrity' -Wait -PassThru -WindowStyle Hidden).ExitCode
(Start-Process -FilePath $exe -ArgumentList '--check-download-dir "D:\My Videos"' -Wait -PassThru -WindowStyle Hidden).ExitCode
```

第一项返回 0 表示中完整性，20 表示低于中完整性，21 表示无法读取，22 表示高于普通权限。第二项测试临时文件的创建、写入、改名和清理，成功返回 0。 可用 `--check-video "D:\My Videos\sample.mp4"` 检查已有 MP4 的结构。返回 0 表示通过，30 表示结构无效或不支持，31 表示无法读取。

</details>

## 许可与致谢

感谢 [JoeanAmier 和 DouK-Downloader V5.8 贡献者](https://github.com/JoeanAmier/TikTokDownloader/releases/tag/5.8)。DouyinDesk 参考了该项目的分享链接下载与高画质选择体验，独立维护 Rust 桌面实现，不捆绑或调用其 Python 程序。项目与抖音、字节跳动及上游作者无官方隶属关系。

本项目按 [GNU GPL v3.0](LICENSE) 开源，不提供担保。GPUI、GPUI Kit、Wry、WebView2、Lucide、ureq 等组件遵循各自的许可。详见[第三方项目与署名](THIRD_PARTY_NOTICES.md)及[完整依赖和许可文本](THIRD_PARTY_LICENSES.txt)。应用内也可通过 **设置与账号 → 关于与诊断 → 开源许可** 离线查看。

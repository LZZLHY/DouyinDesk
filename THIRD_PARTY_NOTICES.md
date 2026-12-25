# DouyinDesk 的来源与第三方许可

DouyinDesk © 2026 LZZLHY 与贡献者。项目源码按 GNU General Public License 第 3 版（GPL-3.0-only）提供，不作担保。许可全文见 [LICENSE](LICENSE)。项目源码位于 <https://github.com/LZZLHY/DouyinDesk>。

## 功能参考

感谢 **JoeanAmier 与 DouK-Downloader 贡献者**。参考项目为 [DouK-Downloader V5.8](https://github.com/JoeanAmier/TikTokDownloader/releases/tag/5.8)，仓库原名 TikTokDownloader，版本对应 [207e218](https://github.com/JoeanAmier/TikTokDownloader/tree/207e2184e1004f4f5bf87fb69231f3bb5731adbb)。上游使用 [GNU GPL v3.0](https://github.com/JoeanAmier/TikTokDownloader/blob/5.8/license)，另见[上游说明和免责声明](https://github.com/JoeanAmier/TikTokDownloader/blob/5.8/README.md)。

DouyinDesk 参考了上游通过分享链接保存作品、优先选择高画质文件的使用方式。桌面界面、浏览器交互和下载流程由本仓库的 Rust 与 JavaScript 实现。构建和运行均不调用 DouK 的 Python 程序，仓库也不包含其安装包、用户配置或二进制文件。本项目独立维护，原作者未参与本版本维护，不为本版本提供支持或担保。

2026-12-25 的 0.2.0 版本在原有 DouyinDesk 桌面原型上增加地址栏、持久化目录、下载队列和许可查看入口，调整了作品识别、下载校验及文件写入方式。0.2.1 同日改进了 Windows 文件夹选择、路径输入、写入检测和任务恢复。项目采用与上述参考项目相同的 GPL 第 3 版，并保留第三方组件各自的许可。

## 构建使用的主要项目

| 项目与锁定版本 | 用途 | 上游许可 |
| --- | --- | --- |
| [GPUI](https://github.com/zed-industries/gpui) 0.3.0 | 窗口、绘制、事件及系统对话框 | Apache-2.0 |
| [windows-rs](https://github.com/microsoft/windows-rs) 0.62.2 | Windows Shell 原生文件夹选择器、文件剪贴板、COM 接口及进程完整性检查 | MIT 或 Apache-2.0 |
| [raw-window-handle](https://github.com/rust-windowing/raw-window-handle) 0.6.2 | 将文件夹选择器与主窗口关联 | MIT、Apache-2.0 或 Zlib |
| [GPUI Kit](https://github.com/longbridge/gpui-kit) 1.1.0，含 gpui-base、gpui-component、gpui-kit-assets 和 gpui-webview | 桌面控件、图标资源与网页子窗口 | Apache-2.0，图标另见下文 |
| [Wry](https://github.com/tauri-apps/wry) 0.57.4 | WebView2 嵌入、网页通信与持久化上下文 | Apache-2.0 或 MIT |
| [webview2-rs](https://github.com/wravery/webview2-rs) 0.39.1 | WebView2 COM 绑定 | MIT，SDK 加载器另见下文 |
| [ureq](https://github.com/algesten/ureq) 2.12.1 | 流式下载与连接复用 | MIT 或 Apache-2.0 |
| [rustls](https://github.com/rustls/rustls) 0.23.49 和 [ring](https://github.com/briansmith/ring) 0.17.14 | HTTPS 传输 | rustls 为 Apache-2.0、ISC 或 MIT，ring 为 Apache-2.0 与 ISC，附带声明见清单 |
| [url](https://github.com/servo/rust-url) 2.5.9 | 网址解析和重定向检查 | MIT 或 Apache-2.0 |
| [Serde](https://github.com/serde-rs/serde) 1.0.230 与 [serde_json](https://github.com/serde-rs/json) 1.0.157 | 解析网页消息和读写设置 | MIT 或 Apache-2.0 |
| [smol](https://github.com/smol-rs/smol) 2.0.2 | 异步消息、定时器与文件夹检查 | Apache-2.0 或 MIT |
| [dirs](https://github.com/soc/dirs-rs) 6.0.0 | Windows 用户数据路径 | MIT 或 Apache-2.0 |
| [tempfile](https://github.com/Stebalien/tempfile) 3.27.0 | 独占临时文件及防覆盖保存 | MIT 或 Apache-2.0 |
| [open](https://github.com/Byron/open-rs) 5.4.5 | 用系统默认应用打开文件夹、许可文件和项目主页 | MIT |
| [winresource](https://github.com/BenjaminRi/winresource) 0.1.34 | 编译 Windows 图标及版本资源 | MIT |
| [RustCrypto SHA-2](https://github.com/RustCrypto/hashes) 0.11.3 | 发行工具核对 EXE 和生成 SHA-256 校验文件 | MIT 或 Apache-2.0 |

- 工具栏图标取自 gpui-kit-assets 随附的 [Lucide](https://lucide.dev/)（ISC），其中部分图标源自 [Feather](https://github.com/feathericons/feather)（MIT）。清单收录其 LICENSE-LUCIDE，包括 Lucide 和 Cole Bemis 的署名及许可。
- MSVC 构建通过 webview2-com-sys 静态链接 [Microsoft.Web.WebView2 1.0.3800.47](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47) 的 WebView2Loader。Microsoft 的[许可及免责声明](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License)随文附入 [licenses/Microsoft.Web.WebView2.txt](licenses/Microsoft.Web.WebView2.txt) 和完整清单。浏览器运行时由 Windows 上单独安装的 [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) 提供，遵循微软相应条款。
- 间接依赖 [option-ext 0.2.0](https://crates.io/crates/option-ext/0.2.0) 按 MPL-2.0 提供。本项目未修改该组件，可获取[对应版本的源码](https://crates.io/api/v1/crates/option-ext/0.2.0/download)。
- 抖音网页由平台提供，相关服务、商标与用户内容归各自权利人所有，项目许可不涵盖这些内容。DouyinDesk 与抖音、字节跳动、微软及上述项目不存在官方隶属或背书关系。

## 完整清单与再分发

[THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt) 收录 Windows x64 MSVC 普通依赖和构建依赖的版本、来源、许可表达式及随包版权和许可文本。引用编号相同表示共享同一文本。构建辅助包也列入清单，列出某个包不表示它的全部代码都进入了 EXE。运行时可从「设置与账号」进入「开源许可」，离线查看本说明、GPL 全文和第三方清单。

个别 crate 未随包提供所在仓库的许可文件。补充来源包括 [Taffy](https://github.com/DioxusLabs/taffy/blob/d0ab9cf7344d702d2d24774d31e5237bde989c14/LICENSE)、[webview2-rs](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE) 和同一版本的 rust-i18n 根包。SeaHash 4.1.0 按其 Cargo.toml 列明作者并附标准 MIT 文本。提供 Apache-2.0 选项的包另附统一的 Apache 2.0 全文。

重新分发时请保留适用的版权、许可和免责信息。分发修改版时应注明改动和日期，提供二进制时请按 GPL 第 6 条同时提供获取对应源码和构建脚本的方式。

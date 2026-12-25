# Cinema

一套为家庭自托管的中文影院。用浏览器打开自己的片库，在手机、平板和电视上使用兼容 Jellyfin 的客户端，按账号同步收藏和观看进度。

## 网页和原生播放器

网页默认优先直放。选择「播放设置 → 音轨」可切换内嵌音轨，包括没有开放音轨菜单的浏览器。切换时保留时间、暂停状态、倍速、音量和已选字幕。「声音输出」支持自动、本机立体声、本机处理画面和声音、默认音轨原始直放。自动模式会在已知不兼容、原生解码失败或浏览器报告持续没有解出音频时尝试本机处理。解码失败时可换轨或切换到兼容客户端。

| 播放路径 | 能力与限制 |
| --- | --- |
| 原始直放 | 浏览器自行解码。能处理的容器、画面和多声道输出取决于平台。 |
| 本机立体声 | 支持常见 MKV、MP4、WebM、MOV 和 MPEG-TS 组合。按需载入 AC-3、E-AC-3、DTS 和 TrueHD 解码器，其他音轨依赖本机能力。尽量保留视频压缩数据，混合声音为双声道 Opus 或 AAC。不会保留 Atmos 对象音效或多声道直通。 |
| 本机处理画面和声音 | 优先使用 WebCodecs，提供 HEVC 和 ProRes 解码扩展，尝试在设备上编码为 H.264 或 VP9。需要足够的算力，可能损失 HDR、色深和画质。4K 实时性取决于设备。 |
| 原生客户端 | Android 手机和平板使用 [Findroid](https://github.com/jarnedemeulemeester/findroid)，硬解异常时可以切换到 mpv 并关闭硬件解码。iOS、iPadOS 和电视请按系统选择 [Jellyfin 客户端](https://jellyfin.org/downloads/clients/)。使用独立的原生客户端入口，网页里的解码器只在网页内运行。 |

### 预加载和播放状态

网页自动模式在支持的容器和编码组合上使用分段缓冲。能直接解码的音视频只在本机重新封装，默认保持原画和原始音轨。原文件直放模式由浏览器管理下载。原生客户端使用各自的缓冲策略。

- 网页尽快起播，持续向前预载，目标为 5 分钟。根据实际读取速度、片源平均码率和播放倍速决定何时补充缓存。网速不足时提前补充，网速充裕时分批读取。持续吞吐低于播放需求时，缓存仍可能耗尽。
- 播放设置以 MB/s 显示最近约 5 秒的接收网速和当前倍速预计所需的网速。预计所需网速 = 文件平均码率（Mbps）× 播放倍速 ÷ 8，高码率片段可能需要更高的网速。浏览器自行管理缓冲时，接收网速显示为「—」。缺少文件大小或时长时，预计所需网速显示为「—」。
- 剩余缓冲按当前倍速折算。已预载时长包含待送入播放器的连续媒体片段，可立即播放时长只计算浏览器已接收的连续播放区间。只在播放设置里显示统计信息。
- 临时片段队列在常规桌面上以 576 MiB 为软上限，在识别出的手机和平板上为 64 MiB，在电视或资源较少的设备上为 32 MiB。省流量模式进一步收紧。每次按完整关键帧组判断，用量可多出一个片段。媒体缓冲、输入缓存和解码器另占内存。设备识别依赖浏览器提供的信息。进行本机视频转换时只提前处理约 10 至 24 秒，减少发热和耗电。
- 缓存仅用于当前播放。退出或切换影片时释放。服务器不保存预载副本。

本机处理需要 HTTPS 或回环地址、Media Source 或 Managed Media Source 和设备支持的编码器。服务器按范围传输原文件，不转换音视频或创建副本。拖动到未缓冲处需要重新读取。AVI 中的 MPEG-4 Part 2、MPEG-2 视频及 ALAC 音轨在 Chromium 上可能仍无法播放，建议使用支持相应格式的原生客户端。接口返回可直放只反映协商结果，设备端仍需具备实际的解码和输出能力。

网页使用 [Mediabunny](https://github.com/Vanilagy/mediabunny) 与相关扩展、hevc.js 和 turbores。解码组件独立部署在本站，按需加载。包含 FFmpeg 组件的扩展附带 LGPL 许可和对应版本的构建说明，见 `/licenses/ffmpeg.txt`、`/licenses/ffmpeg-build.txt` 和 `/licenses/ffmpeg-build-{dts,truehd,aac-encoder}.txt`。可按构建说明替换独立的 Worker 并重新构建。其他许可见 `/licenses/mediabunny.txt`、`/licenses/hevc.txt`、`/licenses/hevc-plugin.txt` 和 `/licenses/turbores.txt`。

## 功能

- Vue 3 首页按当前片库显示续播、追剧、分类、制片厂和影片横排。电影和剧集页支持筛选、排序和选集。按 `/` 搜索，按 `Esc` 清空或退出。搜索记录只保留在当前页面会话，独立片库不记录。
- 右上角设置可管理账号和片库，调整默认倍速、快进快退间隔及字幕偏好。这些播放偏好保存在当前浏览器。
- 自研播放器支持原画直放、拖动、快进快退、倍速、全屏、画中画、版本选择、外挂 SRT / VTT / ASS / SSA 和本机字幕。支持常见中文编码、字号和正负 60 秒的时间校准。本机文件在浏览器内处理，ASS 和 SSA 只显示文本，忽略特效和绘图。
- Rust 服务内嵌网页，代理 Jellyfin 用户认证、媒体查询、HTTP Range 和播放进度。浏览器只持有 HttpOnly 会话 Cookie。重启服务或 12 小时后需要重新登录。
- 进入「点片」先看近两个自然年的热门电影和中文简介，可切换今年新片、高分精选、最近收录和经典热榜。电视剧按更新浏览单集。点海报多选，序号表示下载顺序。用卡片下方的菜单切换版本，点片名查看详情。切换分类和加载更多时保留选择。点击底部「下载」提交勾选的项目，每批至多 100 项。
- 批量下载按勾选顺序逐一执行。提交时按目录大小额外预留 1%（每项最多额外 16 MiB），超过预留的项目等待管理员确认。任务失败或五分钟没有文件进度会让后面的任务继续。重启后未完成任务暂停，管理员可以恢复。
- 管理员和获授权家人可以在「点片 → 在线点片」按中文名、原名或 IMDb 编号搜索电影和电视剧。选中条目，电视剧再选季或单集，按实际可用的清晰度、大小和做种数选择版本。每次点击「确认点片」只提交所选版本。核对通过后自动排队、下载、入库。目录与实际字节数不同会停在预览页重新确认。
- 「公开片源」可单独搜索 Internet Archive 的开放许可视频。「磁力 / 种子」可手动预览公开 BT v1 资源，检查文件和剩余空间，再确认下载。支持单任务排队、暂停、恢复、取消并保留文件、单独清理未完成文件、移除记录、同盘入库和请求刷新媒体库。新任务入库后，点片页按文件路径与当前用户可见的 Jellyfin 条目匹配，识别成功后可以直接播放。
- 账号设置可修改密码。管理员可创建家庭及电视账号、为家人授权点片、停用与恢复访问、刷新片库、恢复或永久删除回收站中的影片。
- Docker Compose 提供网页入口、Jellyfin、独立的下载进程和可选的原生客户端入口。main 通过测试后发布受校验的镜像，服务器自动拉取并检查。可启用播放和下载期间暂缓升级的保护。

网页只请求原始媒体文件，解码由设备负责。设备不支持某种封装、视频、音频或字幕时，请改用兼容客户端或已有的其他版本。原生客户端入口启用前，须在 Jellyfin 禁用每个用户的视频转码、音频转码和重封装。

家庭和独立片库使用不同的 Jellyfin 实例。独立模式通过单独的 Compose 项目、媒体路径、账号和网络隔离，支持本地编号识别与分类标签。移除仅限独立目录里的单版本电影，先进入回收站，永久删除需要再次输入片名。

## 开始使用

已有 Jellyfin 的用户可以先在本机只启动网页和 Rust 服务。以下示例在 Linux 运行，容器通过主机网络连接本机 Jellyfin。请保持默认回环监听。

```sh
docker build -t cinema:local .
docker run --rm --network host cinema:local
```

打开 [本地影院](http://127.0.0.1:8080/)，用 Jellyfin 用户登录。默认上游为 `http://127.0.0.1:8096`，可通过 `CINEMA_JELLYFIN_URL` 指定可信的内网服务。此模式不启用下载。服务器外挂字幕需要挂载和 Jellyfin 完全一致的媒体库路径。

完整的初次安装、原生客户端、自动发布、备份与恢复见 [Docker 部署指南](deploy/README.md)。

## 开发

使用 Linux 或 WSL、Rust stable、C 编译器、Node.js 22.12+、npm、Python 3.10+。先构建网页，再编译 Rust。

```sh
(cd web && npm ci --ignore-scripts && npm run build)
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
python3 tests/integration.py --binary target/debug/cinema
python3 -B tests/queue_flow.py target/debug/cinema
python3 -B tests/update.py
node --experimental-strip-types tests/subtitles.mjs
cargo run --locked -- serve
```

集成测试在回环地址模拟 Jellyfin，验证登录、跨站请求保护、播放授权、分段请求、字幕、进度、点片预览和空间不足时的拒绝行为。队列测试用临时目录和本地 Unix 套接字验证暂停、恢复、重启、清理、入库、索引匹配与更新保护。测试不连接真实片库或外部下载节点。

| 目录 | 作用 |
| --- | --- |
| `web/src` | 影院首页、播放器、点片界面 |
| `src/main.rs` | 会话、路由、请求保护和内嵌资源 |
| `src/media.rs` | Jellyfin 查询、原画代理与播放事件 |
| `src/downloads.rs` | SQLite 队列、磁盘预占、入库 |
| `src/downloads/library.rs` | 原子入库、崩溃恢复与片库匹配 |
| `src/downloads/engine.rs` | 通过 Unix 套接字通信的 librqbit 进程 |
| `src/downloads/catalog.rs` | 公开授权索引、HTTP 分段续传和文件校验 |
| `deploy` | Compose、TLS 入口和受限发布命令 |

### 可选的播放回归测试

用带 x264、x265、VP9、DTS、TrueHD 和 E-AC-3 编码器的 FFmpeg 执行 `python tests/codec_fixtures.py /tmp/cinema-samples`。使用新目录，仅在本机隔离的 Jellyfin 电影库中读取这些合成声画，关闭该测试账号的音视频转码和重封装。让本机 Cinema 连接这个测试库。通过环境变量 `CINEMA_FIXTURE_USER` 和 `CINEMA_FIXTURE_PASSWORD` 提供临时测试账号。

- `python tests/native_profiles.py --port 8096` 在 Jellyfin 的回环端口模拟手机、平板、电视和受限 iPad 配置，检查播放协商、禁用转码、音轨及原片的首段和中段响应。
- `python tests/device_playback.py --port 8080 --channel chrome` 使用 Python Playwright 和本机浏览器验证视频帧、中置测试音频率、暂停切轨、播放位置及本机画面转换。可换为 `msedge`。使用实际测试端口。

预载策略单元测试可用 `node --experimental-strip-types tests/preload.mjs` 运行。浏览器测试使用 `tests/integration.py --binary target/debug/cinema --video <合成样片> --preview-port <端口>` 在连续两个本地端口分别提供 375 秒的 H.264 + E-AC-3 MKV 和 H.264 + AAC MP4，关键帧间隔 2 秒。设置临时的 `CINEMA_PREVIEW_PASSWORD` 后运行 `python tests/preload.py --port <第一个端口>`。可选 `--compact-port` 指向第三个测试服务，使用 360 秒、约 2.7 Mbps 的 H.264 + AAC MP4 验证小内存设备策略。

## 使用边界

只处理有权使用、下载和分享的内容。预览磁力链接时会向 DHT 查询元数据，下载期间会上传已获取的分片。默认关闭 tracker 和局域网发现，不支持私有种子。磁力链接使用 40 位十六进制 BTIH。只将视频和字幕入库。BT 包内每个不超过 4 MiB 的 NFO、TXT、JPG、JPEG、PNG 和 SFV 附件随包校验后由下载进程移除。最多 4096 个文件，种子元数据最多 2.8 MB。影片和合集均无固定容量上限。

[数据来源与免费渠道对比](SOURCES.md) 说明了各个榜单的筛选和回退规则。电影精选榜使用 Cinemeta 顺序与实际版本取交集，按 IMDb 编号经 Jellyfin 向 TMDB 查询中文资料，并由 Wikidata 补充译名。隔离的下载进程按页查询 YTS 电影和 EZTV 剧集版本。海报通过固定的 MetaHub 域名读取，缺图时显示片名。总数为上游目录统计，未提供有效影片编号、季集号或版本数据的条目会被过滤，同一集的多个版本合并显示。

在线搜索由隔离的下载进程将关键词发给 Cinemeta。打开条目后按影片编号向 YTS 和 API Bay 查询版本，电视剧还会发送原名与季集号。开放短片可从 Internet Archive 直下。在线 BT 版本按公开哈希向 iTorrents 查询种子元数据，校验信息哈希，失败后尝试 DHT。手动输入的磁力链接仍只使用 DHT。第三方不会收到登录凭据。索引与可用性随时间和网络变化，版本名、做种数及整季范围来自发布者，无法保证每个版本都能下载或包含所有集。目录不提供版权授权。

任务默认限速为下载 5 MiB/s、上传 512 KiB/s，连接上限 32。管理员可在点片页调整，新开始和恢复的任务使用新设置。浏览、搜索、收藏及服务重启不会自动开始下载。运行中的任务在重启后转为暂停。已取消的任务可手动继续。不会自动删除影片或覆盖同名目录。

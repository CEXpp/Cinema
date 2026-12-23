# Cinema

一套为家庭自托管的中文影院。用浏览器打开自己的片库，在手机、平板和电视上使用兼容 Jellyfin 的客户端，按账号同步收藏和观看进度。

## 网页播放与杜比音轨

默认直放原文件。当影片的默认内嵌音轨是 AC-3 或 E-AC-3，且浏览器无法原生处理时，网页会按需加载本机解码器，将声音混合成立体声，用 Opus 或 AAC 播放。视频压缩数据原样保留。支持的浏览器可在「播放设置 → 声音输出」切换「自动」「本机解码」与「原始音轨直放」。立体声模式不保留 Atmos 对象音效。

本机处理支持 MKV 和 MP4，依赖 HTTPS 或本机回环地址、Media Source Extensions、WebCodecs 音频编码和设备对原视频格式的播放支持。跨段跳转需要重新缓冲。服务器只提供文件范围读取，不转换音视频，也不写入新的影片文件。

浏览器使用 [Mediabunny](https://github.com/Vanilagy/mediabunny) 和 [@mediabunny/ac3](https://mediabunny.dev/guide/extensions/ac3)（MPL-2.0）。后者包含 FFmpeg 的本地编解码组件（LGPL-2.1 或更新），见 [FFmpeg 对应源码](https://github.com/FFmpeg/FFmpeg/tree/60a2818f76dcd1fee3155b1791304af104a0fc1b)。网站随附 `/licenses/mediabunny.txt`、`/licenses/ffmpeg.txt` 和 `/licenses/ffmpeg-build.txt`。可按构建说明替换独立的 `/assets/dolby.worker.js` 后重新构建。

## 功能

- Vue 3 首页按当前片库显示续播、追剧、分类、制片厂和影片横排。电影和剧集页支持筛选、排序和选集。按 `/` 搜索，按 `Esc` 清空或退出。搜索记录只保留在当前页面会话，独立片库不记录。
- 右上角设置可管理账号和片库，调整默认倍速、快进快退间隔及字幕偏好。这些播放偏好保存在当前浏览器。
- 自研播放器支持原画直放、拖动、快进快退、倍速、全屏、画中画、版本选择、外挂 SRT / VTT / ASS / SSA 和本机字幕。支持常见中文编码、字号和正负 60 秒的时间校准。本机文件在浏览器内处理，ASS 和 SSA 只显示文本，忽略特效和绘图。可用音轨取决于浏览器暴露的能力。
- Rust 服务内嵌网页，代理 Jellyfin 用户认证、媒体查询、HTTP Range 和播放进度。浏览器只持有 HttpOnly 会话 Cookie。重启服务或 12 小时后需要重新登录。
- 进入「点片」先看近两个自然年的热门电影和中文简介，可切换今年新片、高分精选、最近收录和经典热榜。电视剧按更新浏览单集。点海报多选，序号表示下载顺序。用卡片下方的菜单切换版本，点片名查看详情。切换分类和加载更多时保留选择。点击底部「下载」提交勾选的项目，每批至多 100 项。
- 批量下载按勾选顺序逐一执行。提交时按目录大小额外预留 1%（每项最多额外 16 MiB），超过预留的项目等待管理员确认。任务失败或五分钟没有文件进度会让后面的任务继续。重启后未完成任务暂停，管理员可以恢复。
- 管理员和获授权家人可以在「点片 → 在线点片」按中文名、原名或 IMDb 编号搜索电影和电视剧。选中条目，电视剧再选季或单集，按实际可用的清晰度、大小和做种数选择版本。每次点击「确认点片」只提交所选版本。核对通过后自动排队、下载、入库。目录与实际字节数不同会停在预览页重新确认。
- 「公开片源」可单独搜索 Internet Archive 的开放许可视频。「磁力 / 种子」可手动预览公开 BT v1 资源，检查文件和剩余空间，再确认下载。支持单任务排队、暂停、恢复、取消并保留文件、单独清理未完成文件、移除记录、同盘入库和请求刷新媒体库。新任务入库后，点片页按文件路径与当前用户可见的 Jellyfin 条目匹配，识别成功后可以直接播放。
- 账号设置可修改密码。管理员可创建家庭及电视账号、为家人授权点片、停用与恢复访问、刷新片库、恢复或永久删除回收站中的影片。
- Docker Compose 提供网页入口、Jellyfin、独立的下载进程和可选的原生客户端入口。main 通过测试后发布受校验的镜像，服务器自动拉取并检查。可启用播放和下载期间暂缓升级的保护。

网页只请求原始媒体文件，解码由设备负责。没有内置浏览器本地转码器。设备不支持某种封装、视频、音频或字幕时，请改用兼容客户端或已有的其他版本。原生客户端入口启用前，须在 Jellyfin 禁用每个用户的视频转码、音频转码和重封装。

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

## 使用边界

只处理有权使用、下载和分享的内容。预览磁力链接时会向 DHT 查询元数据，下载期间会上传已获取的分片。默认关闭 tracker 和局域网发现，不支持私有种子。磁力链接使用 40 位十六进制 BTIH。只将视频和字幕入库。BT 包内每个不超过 4 MiB 的 NFO、TXT、JPG、JPEG、PNG 和 SFV 附件随包校验后由下载进程移除。最多 4096 个文件，种子元数据最多 2.8 MB。影片和合集均无固定容量上限。

[数据来源与免费渠道对比](SOURCES.md) 说明了各个榜单的筛选和回退规则。电影精选榜使用 Cinemeta 顺序与实际版本取交集，按 IMDb 编号经 Jellyfin 向 TMDB 查询中文资料，并由 Wikidata 补充译名。隔离的下载进程按页查询 YTS 电影和 EZTV 剧集版本。海报通过固定的 MetaHub 域名读取，缺图时显示片名。总数为上游目录统计，未提供有效影片编号、季集号或版本数据的条目会被过滤，同一集的多个版本合并显示。

在线搜索由隔离的下载进程将关键词发给 Cinemeta。打开条目后按影片编号向 YTS 和 API Bay 查询版本，电视剧还会发送原名与季集号。开放短片可从 Internet Archive 直下。在线 BT 版本按公开哈希向 iTorrents 查询种子元数据，校验信息哈希，失败后尝试 DHT。手动输入的磁力链接仍只使用 DHT。第三方不会收到登录凭据。索引与可用性随时间和网络变化，版本名、做种数及整季范围来自发布者，无法保证每个版本都能下载或包含所有集。目录不提供版权授权。

任务默认限速为下载 5 MiB/s、上传 512 KiB/s，连接上限 32。管理员可在点片页调整，新开始和恢复的任务使用新设置。浏览、搜索、收藏及服务重启不会自动开始下载。运行中的任务在重启后转为暂停。已取消的任务可手动继续。不会自动删除影片或覆盖同名目录。

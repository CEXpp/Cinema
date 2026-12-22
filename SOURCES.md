# 点片页的数据来源与免费渠道

选片先看热度和年份，下载前再看具体版本。榜单、海报和播放渠道都不能证明某个文件可以下载。家庭自用场景下，以下组合无需新增付费订阅或向影院配置第三方密钥。

## 已接入

| 用途 | 来源及使用方式 | 局限 |
| --- | --- | --- |
| 影片发现 | [Cinemeta 公开目录](https://v3-cinemeta.strem.io/manifest.json) 提供电影榜单、搜索、IMDb 编号和剧集信息。近期热门保留当前和上一自然年的影片。今年新片只取当年。高分精选从热榜中按页选择评分至少 7.0 的作品。 | 公开接口当前无需密钥，服务和排序可能变化。榜单是精选，无法代表全网实时热度。 |
| 中文标题、简介 | [Jellyfin 内置元数据服务](https://jellyfin.org/docs/general/server/metadata/) 按 IMDb 编号向 TMDB 查询简体中文资料。遇到不同影片编号、年份明显冲突等情况会保留原名。 | [TMDB](https://developer.themoviedb.org/docs/faq) 非商业用途免费，须遵守署名要求。禁用提供方或无查询权限时可能缺少简介。 |
| 译名补充 | [Wikidata](https://www.wikidata.org/wiki/Wikidata:Data_access) 通过 IMDb 编号批量查中文标签。 | 结构化数据按 CC0 提供。新片可能没有条目，查询服务会限流。 |
| 图片 | 海报和精选剧照由隔离进程根据 IMDb 编号从 MetaHub 请求，检查域名、格式与大小。 | 缺少剧照时改用海报。图片不随项目发布，权利归原权利人。 |
| 版本目录 | 电影按 IMDb 编号匹配现有 YTS 目录。电视剧从 EZTV 取更新并合并同一集的版本。详情也会查询 API Bay。 | 目录只说明发布者报告的版本、大小和做种情况。实际在线情况、文件内容和授权需要另外确认。 |
| 开放授权影片 | 「公开片源」通过 [Internet Archive](https://archive.org/developers/md-read.html) 搜索带许可信息的项目，按允许的许可和文件类型筛选。 | 每个项目授权不同。使用前核对原页面、作者、许可和署名要求。 |

「最近收录」按版本收录时间浏览电影目录，老片新版本也会出现。「经典热榜」按累计下载量排序。跨榜单、搜索和加载更多时，待下载清单保留勾选顺序。中文显示名不会改写下载目标、影片编号或版本。

为了限制外部请求，每页榜单最多核对 20 个候选，最多并行查询 4 个版本。过滤已知的未来上映日期、无匹配编号、年份差异过大或无所选清晰度的条目。结果缓存 15 分钟。上游异常时优先显示当日 6 小时内的缓存，再尝试按年份或评分筛选的版本目录。页面会标明回退状态。中文资料独立加载，内存缓存 6 小时。

搜索词、公开影片编号和必要的季集号会发往对应服务。登录令牌只发往本机部署的 Jellyfin。浏览和勾选不会启动下载。只提交有权下载和分享的内容。

## 其他免费或有免费额度的选项

| 渠道 | 适合的场景 | 暂未作为默认来源的原因 |
| --- | --- | --- |
| [TMDB Trending](https://developer.themoviedb.org/docs/popularity-and-trending) | 日榜、周榜、原始语言和本地化资料 | 直接调用需单独申请应用凭证。当前复用 Jellyfin 查询资料，榜单独立获取。 |
| [IMDb 数据集](https://developer.imdb.com/non-commercial-datasets/) | 每日更新的别名、年份、评分和演员数据，适合离线比对 | 限个人非商业用途，需自行导入和更新。没有发行文件。 |
| [TVmaze](https://www.tvmaze.com/api) | 播出日历、分季分集、剧集变更 | 公开 API 有速率限制，须按 CC BY-SA 署名并遵守相同方式共享要求。 |
| [Bangumi](https://bangumi.github.io/api/) | 动画专题、条目与章节 | 更适合动画专题，需要处理跨库编号和季度映射。 |
| [OMDb](https://www.omdbapi.com/apikey.aspx?__EVENTTARGET=freeAcct) | 根据编号查详情 | 需申请密钥，免费额度为每天 1,000 次。 |
| [TMDB Watch Providers](https://developer.themoviedb.org/reference/movie-watch-providers) | 分地区查询订阅、租赁或购买平台 | 需额外标注 JustWatch，平台信息不提供可直接入库的文件。 |

This product uses the TMDB API but is not endorsed or certified by TMDB.

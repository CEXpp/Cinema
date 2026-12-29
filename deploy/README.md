# Docker 部署与维护

## 首次准备

目标环境为 Linux、Docker Engine 和 Docker Compose v2。推荐在开发机或 CI 构建与服务器架构相同的镜像，避免小型服务器编译 Rust。以下命令在仓库根目录运行。

```sh
docker build -t cinema:local .
docker save cinema:local | gzip -1 > /tmp/cinema.tar.gz
```

将镜像包和本目录的 Compose 文件、`caddy` 目录、`.env.example` 安全传到部署主机。示例使用 `/opt/cinema` 存放配置。在服务器首次安装时加载镜像，准备数据目录。命令假设是新建空目录，已有数据时请先备份并逐项检查权限。

```sh
docker load < /tmp/cinema.tar.gz
cd /opt/cinema
umask 077
cp -n .env.example .env
root=/srv/cinema
install -d -m 0750 -o 10001 -g 10001 "$root/family" "$root/family/library" "$root/family/library/Movies" "$root/family/library/Series"
install -d -m 0770 -o 10002 -g 10001 "$root/family/incoming" "$root/ipc"
install -d -m 0700 -o 10001 -g 10001 "$root/state"
install -d -m 0700 -o 10003 -g 10003 "$root/jellyfin/config" "$root/jellyfin/cache"
install -d -m 0700 "$root/tls"
```

在 `.env` 填写自己的域名、数据根目录和绑定地址。不要填写协议、端口或路径。首次保持回环监听。将匹配网页域名的完整证书链和私钥放在 `tls/fullchain.pem` 和 `tls/privkey.pem`，仅允许网关进程读取。示例使用宿主机管理的证书，更新后重载 Caddy。默认不占用 80 或 443。

下载目录和片库必须位于同一文件系统，支持 Linux 的无覆盖重命名。下载进程只挂载暂存目录和通信目录，Jellyfin 只读挂载家庭片库。保护 `state` 目录，SQLite 中的未完成任务可能包含种子元数据。

### 家庭影院的多个访问域名

网页通过反向代理或 CDN 使用其他地址时，在服务器的 `.env` 设置 `CINEMA_EXTRA_ORIGINS`。例如：

```dotenv
CINEMA_EXTRA_ORIGINS=https://cinema.example.com,https://www.cinema.example.com
```

保留原有的 `CINEMA_ORIGIN`。额外来源使用相同协议，按浏览器发送的协议、主机名和端口精确匹配，省略默认端口，不带路径、尾斜杠或通配符。HTTP 仅限本机调试。反向代理应保留浏览器的 Origin。此设置不会让不同域名共享登录 Cookie，也不适用于独立片库。

更新已有部署时，确认 `compose.yaml` 已将变量传给 `cinema`，再使用已验证的新镜像重建该服务。留空时只接受主来源。

### 自动申请及续期证书

若没有自备证书，将 `compose.https.yaml` 复制为 `compose.override.yaml`，保留 `caddy/Automatic`，并创建空的 tls 目录。先完成下述 Jellyfin 初始化，再启动网关。将域名解析到服务器并绑定可达的地址，开放 TCP 80 用于 HTTP-01 与重定向，TCP 8920 用于网页。Caddy 在命名卷内保存证书并自动续期。访问时填写完整网址和 8920 端口。首次注册证书前请确认接受证书机构协议。

## 初始化 Jellyfin

```sh
docker compose -f compose.yaml -f compose.setup.yaml up -d jellyfin
```

通过 SSH 本地端口转发访问部署主机的 `127.0.0.1:18096`。完成初始化，设置强密码，按家庭成员创建账号。添加电影库 `/srv/cinema/family/library/Movies` 和剧集库 `/srv/cinema/family/library/Series`，选择中文元数据，启用目录监测。仅向管理员授予管理权限。新建用户时也要执行下面的检查。

1. 在 Jellyfin 用户策略中允许媒体播放，关闭视频转码、音频转码和无需重新编码的视频转换（重封装）。检查所有账号，包括管理员。
2. 电视和家庭账号只授权所需媒体库，关闭管理、删除和下载权限。不要把独立私人媒体混入该实例。
3. 确认初始化完成，重新用常规配置创建 Jellyfin 容器，收回临时端口。

```sh
docker compose config --quiet
docker compose up -d --force-recreate jellyfin
docker compose up -d --wait
docker compose ps
```

通过隧道或受信内网访问 `https://cinema.example.com:8920`，域名应解析到实际监听地址。验证登录、播放、拖动、字幕、退出后续播和普通账号权限。确认 Jellyfin 控制台显示 Direct Play。用不兼容格式检查不会触发转码。需要外部访问时先配置可信网络、防火墙和证书，再调整绑定地址。避免公开未完成初始化的服务和 8096 端口。

## 手机、平板与电视

浏览器访问自研网站。原生客户端需要 Jellyfin API。建议给原生入口使用独立域名和仅家庭可达的网络。先确认所有用户策略已设置。填写 `CINEMA_CLIENT_HOST` 和 `CINEMA_CLIENT_BIND_IP`，为此域名准备 `client-tls/fullchain.pem` 和 `client-tls/privkey.pem`。该入口会代理完整 Jellyfin 服务，默认关闭。

```sh
docker compose -f compose.yaml -f compose.clients.yaml up -d --wait
```

如需同域名自动证书与两个入口，在完成初始化后，将 `compose.multidevice.yaml` 复制为 `compose.override.yaml`，同时保留 `caddy/Multidevice`。TCP 8920 用于网页，8921 提供 Jellyfin 接口。两者共用证书，需持续开放 80。网关剥离发往原生入口的 Cookie，并屏蔽部分运维路径。原生入口仍然提供大部分 Jellyfin API，请使用独立的低权限账号、强密码及网络访问限制，及时升级 Jellyfin。

从 [Jellyfin 客户端目录](https://jellyfin.org/downloads/clients/) 选择兼容设备的应用。服务器地址示例为 `https://play.example.com:8921`。电视需支持相应 Android TV 应用或使用兼容盒子。实际的 HDR、多声道、硬解和音轨能力需按设备验证。使用同一用户可共享 Jellyfin 的续播进度。家庭成员分别使用自己的账号。

## 在家庭影院顶部增加「发现」

在家庭服务的 Compose 覆盖文件中合并 `compose.family-discovery.yaml` 的 `services.cinema` 配置，保留已有入口和网络。仅为网页服务只读挂载服务器上的 `/opt/cinema/secrets/fansdb.key`，父目录 0700、文件 0400、属主 10001。请勿把实际密钥写入仓库、镜像或日志。重建 cinema 服务后，管理员刷新页面即可在「点片」右侧打开「发现」。未启用此配置时不显示入口。

家庭管理员使用现有登录和家庭队列。仅管理员可查询 FansDB、查看封面并通过免费索引查找资源。点击「查找资源」会将关键词发送至 Knaben 与 Sukebei，搜索结果不保证可下载或有分享授权。逐片预览并确认后，影片会存入家庭电影库，所有获准访问该库的账号均可观看。不会读取、迁移或合并已有独立片库。

## 独立片库

私人内容必须使用另一套账号、媒体路径、Jellyfin 配置、缓存和网络。此处的 Compose 文件单独部署，不能与家庭配置合并。独立实例使用本机回环端口 18920，仅通过禁用代理转发的 SSH 隧道使用。独立媒体服务只有内部网络，默认关闭在线内容查找，未接入任何家庭入口。默认不提供点片、下载管理、家庭账号或回收站接口。

```sh
install -d -m 0700 /opt/cinema-vault /srv/cinema/vault
install -d -m 0700 -o 10103 -g 10103 /srv/cinema/vault/config /srv/cinema/vault/cache
install -d -m 2750 -o 10101 -g 10101 /srv/cinema/vault/library
install -m 0600 compose.private.yaml /opt/cinema-vault/compose.yaml
cd /opt/cinema-vault
docker compose up -d vault-media
docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$(docker compose ps -q vault-media)"
```

使用 SSH 将本机临时端口转到上一步得到的容器内部地址的 8096 端口。在独立 Jellyfin 的初始化页面创建专用强密码，关闭音视频转码与重封装，隐藏账号。配置电影目录 `/srv/cinema/vault/library`，关闭所有联网元数据源，使用同目录海报、NFO、分类和标签。完成后关闭临时转发。在该目录执行 `docker compose up -d --wait`，然后通过 `ssh -N -L 127.0.0.1:18920:127.0.0.1:18920 user@host` 打开 [独立片库](http://127.0.0.1:18920)。确认独立账号和片库正常后，可在主机创建 `/opt/cinema-vault/.managed` 空文件，随家庭版本更新与回退独立网页。首次启用前请确认待回退镜像也支持独立模式。

库内按编号搜索使用影片标题。可用 `python3 vault_index.py /srv/cinema/vault/library` 预览可识别文件数。加上 `--write --category "自定义分类" --tag "标签"` 才在同目录生成 NFO。脚本识别字母加数字的文件名，如 ABC_001，保留已有元数据并跳过链接。建议按子目录处理，确认 NFO 和海报可由组 10101 读取，再扫描媒体库。独立实例的配置和内容应单独加密备份。

### 可选的独立发现页面

仅在独立实例配置。先检查没有同名目录或其他覆盖文件，并使用包含发现功能的已验证镜像。将 FansDB API Key 经本机直连 SSH 标准输入写入服务器 `/opt/cinema-vault/secrets/fansdb.key`，父目录权限 0700，文件属主 10101:10101、权限 0400。不要放入环境变量、日志、镜像或仓库。以下从受信的 deploy 目录运行。

```sh
v=/srv/cinema/vault
install -d -m 0750 -o 10101 -g 10101 "$v/downloads" "$v/downloads/library" "$v/downloads/library/Movies" "$v/library/Downloads" "$v/library/Downloads/library"
install -d -m 0770 -o 10102 -g 10101 "$v/downloads/incoming" "$v/ipc"
install -d -m 0700 -o 10101 -g 10101 "$v/state"
install -m 0600 cinema-vault-isolation.nft /etc/cinema-vault-isolation.nft
install -m 0644 cinema-vault-isolation.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now cinema-vault-isolation.service
install -m 0600 compose.discovery.yaml /opt/cinema-vault/compose.override.yaml
cd /opt/cinema-vault
docker compose config --quiet
docker compose up -d --wait
```

启用自动更新时同时更新主机上的 `cinema-release`，确保独立下载进程与网页同步升级。保留原片库只读挂载。独立下载进程仅可访问暂存目录和独立套接字。已完成的影片通过单独的只读挂载出现在 Jellyfin 的 `library/Downloads/library/Movies`。只有独立管理员登录后可访问「发现」和独立任务记录。停用时先暂停任务、停掉 vault-transfer，移走覆盖文件并按原配置重建 vault 和 vault-media，保留下载目录、状态和凭据备份。

选片通过 FansDB 查询，海报从本站代理读取。点击「查找资源」时才将可编辑的关键词发送到 Knaben 和 Sukebei。免费索引只提供候选，原站可能收费，做种数和标题不能证明可用性或授权。预览会查询公共种子元数据和 DHT，只接受单视频公开 BT v1。逐项核对文件、共享授权和空间后确认，下载时会上传分片。不会自动购买、订阅或抓取平台登录凭据。

## 账号权限

管理员在账号设置里单独给家人授权点片。重新登录或刷新页面后生效。普通成员只能看到自己发起的任务，无法操作下载队列、限速、回收站或其他成员。撤销授权会暂停其排队或运行中的任务。电视账号不能授权点片。新建账号默认关闭服务器转码，独立账号与家庭账号不能互用。

## 管理影片

在影片详情选择移除，核对影片和大小后确认。回收站位于同一盘的 `family/.trash`，可从账号设置恢复。永久删除需输入片名，完成后才释放磁盘空间。操作前检查播放会话、文件类型、链接、名称和清单变化。包含多部视频、子目录、共享附属文件或未知文件的文件夹不支持在线移除。请不要同时从宿主机改动正在整理的目录。

## 点片

公开片源搜索由隔离下载进程向 Internet Archive 发起，只发送手动输入的片名或选定条目的标识。列表按来源提供的许可字段筛选 CC0、CC BY 与 CC BY-SA，不代表已核实上传者的授权。确认前请查看原始来源和署名条件。此模式只下载指定视频，不做种。恢复时核对 HTTP Range 和完整文件摘要，摘要用于发现传输损坏。若源站内容发生变化，请取消任务，确认删除不完整文件后重新选择。

磁力链接和种子支持 BT v1。限速单位为 KiB/s。取消后可继续或单独输入任务名删除未完成文件。仅移除记录不会删除已入库影片。下载中的任务须先暂停。

默认预留 10 GiB，可用 `CINEMA_RESERVE_GIB` 调整。系统按文件系统剩余空间、已分配块和排队任务估算可新增容量。外部进程也会写盘，请保留充足余量。暂停、取消或失败的任务保留文件，恢复时重新计算空间和校验数据。

确认前检查来源及授权、文件名和目标片库。入库文件夹建议写作“片名 (年份)”。已有同名目录会阻止入库。完成后服务使用发起人的会话请求刷新，若会话已失效，在 Jellyfin 中手动扫描。没有自动清理。若需排查，先暂停相关任务，查看 `docker compose ps` 和 `docker compose logs --tail=100 cinema transfer`。不要公开日志、种子、密钥或真实片库信息。

## 自动部署和回退

仓库所有者推送到 main 或在 Actions 手动选择部署时，测试全部通过后发布 Linux amd64 镜像。拉取请求只测试。配置 production 环境仅允许 main 部署。需要暂停人工审核时，保留分支限制并移除该环境的必审人。需要重新开启时在该环境恢复必审人。

服务器从 GitHub 的公开 Releases 拉取镜像，不在 GitHub 存放服务器私钥。只有公开仓库使用此模式。镜像只含构建结果和运行时，不含服务器配置或用户媒体。保护仓库所有者的账号和 main 分支，具备发布权限的人员可以更新服务器代码。

首次安装后，在服务器 `/opt/cinema` 中执行以下步骤。服务端脚本、数据库迁移、Compose、证书配置等变化需要额外核对，自动升级默认只切换 cinema 和 transfer 两个容器，独立网页可按前述步骤加入。

```sh
install -m 0750 cinema-release /usr/local/sbin/cinema-release
install -m 0750 cinema-update.py /usr/local/sbin/cinema-update
install -m 0644 cinema-update.service cinema-update.timer /etc/systemd/system/
printf 'CINEMA_REPO=OWNER/REPO\n' > update.env
chmod 600 update.env
systemctl daemon-reload
systemctl enable --now cinema-update.timer
systemctl start cinema-update.service
journalctl -u cinema-update.service -n 30
```

替换示例中的 OWNER/REPO。默认每五分钟检查一次。更新器检查 main 的提交号、工作流来源和结果、发布资产大小以及双重 SHA-256 校验。512 MiB 限制只针对程序镜像。发布脚本等待容器健康，检查网页和媒体库，失败会尝试切回前一版本。工作流完成后用 `cat /opt/cinema/.deployed` 核实主机实际版本。

若希望网页播放和下载时延后自动更新，先部署带 `cinema idle` 的镜像和本版更新脚本。在各 Compose 目录中验证 `docker compose exec -T cinema cinema idle`，独立片库将服务名改为 `vault`。空闲时退出码为 0，使用中为 75。验证后创建 `/opt/cinema/.check-activity` 空文件。开始拉取和切换镜像前都会查询活动，使用中则推迟到下一个检查周期，查询出错则保留原版本。两次检查无法排除切换瞬间刚开始的会话。没有新心跳的网页播放记录在两分钟后失效。原生客户端直接连接的 Jellyfin 不随网页发布重启。若需要回退至不支持该命令的旧版本，请先停用活动检查标记。

点片页会为本版新导入的任务按路径查找媒体条目。电影选择最大的视频文件，剧集选择路径排序最前的视频。扫描可能延迟，管理员可在点片页重新扫描。旧版本已导入的历史任务没有文件标识，仍可从片库进入播放。任务在原子移动之后意外停止时，重启会核对目录标识和完整文件清单。无法确认归属时保留文件并暂停。

手动回退前先停更新器并检查数据库兼容性。先解决触发回退的问题，再恢复定时器。

```sh
systemctl stop cinema-update.timer
CINEMA_IMAGE=cinema:previous docker compose up -d --no-deps --wait transfer cinema
docker tag cinema:previous cinema:local
```

## 备份和恢复

先暂停任务并停止写入。备份 `.env`、Compose、网关配置、证书、`state`、`jellyfin/config`、家庭片库和需要保留的暂存文件。备份应加密并存放在独立位置。无需备份运行套接字或缓存。恢复时停服，恢复同一时点的数据、目录属主、权限和对应版本的镜像，在回环地址验证后再恢复外部访问。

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

从 [Jellyfin 客户端目录](https://jellyfin.org/downloads/clients/) 选择兼容设备的应用。服务器地址示例为 `https://play.example.com:8921`。电视需支持相应 Android TV 应用或使用兼容盒子。实际的 HDR、多声道、硬解和音轨能力需按设备验证。使用同一用户可共享 Jellyfin 的续播进度。家庭成员分别使用自己的账号。

## 点片

默认预留 10 GiB，可用 `CINEMA_RESERVE_GIB` 调整。系统按文件系统剩余空间、已分配块和排队任务估算可新增容量。外部进程也会写盘，请保留充足余量。暂停、取消或失败的任务保留文件，恢复时重新计算空间和校验数据。

确认前检查来源及授权、文件名和目标片库。入库文件夹建议写作“片名 (年份)”。已有同名目录会阻止入库。完成后服务使用发起人的会话请求刷新，若会话已失效，在 Jellyfin 中手动扫描。没有自动清理。若需排查，先暂停相关任务，查看 `docker compose ps` 和 `docker compose logs --tail=100 cinema transfer`。不要公开日志、种子、密钥或真实片库信息。

## GitHub Actions 发布

推送与拉取请求只运行构建和测试。首次部署和网关配置需要独立完成。后续工作流只切换 Cinema 和 transfer 两个容器的镜像，保留服务器上的 Compose、Jellyfin、证书与数据。若变更配置或数据结构，请在发布前另外审核兼容性并备份。

默认从维护者电脑发布。无需将 SSH 私钥交给 GitHub。审核通过后，Actions 校验镜像并生成绑定本次运行、提交和文件摘要的回执。此模式中 Actions 成功只代表发布已批准，实际部署结果由本机命令和服务器验收确认。

在已安装 gh、Python 3 和 OpenSSH 的电脑上登录 gh，使用已固定 SSH 主机密钥的连接。将 `cinema-release` 安装到服务器的 `/usr/local/sbin/cinema-release`，由管理员管理。新机器首次从流水线安装时，先完成目录、配置、证书及 Jellyfin 初始化。将批准的完整提交号单独一行写入服务器 `/opt/cinema/.initial-release`，仅首次安装需要。使用下面的命令，替换示例参数。

```sh
python3 deploy/release-local.py --repo OWNER/REPO --run RUN_ID --host SSH_ALIAS
```

脚本核对运行状态、审批人、当前 main、回执和镜像摘要，通过 SSH 发送到已有的主机。可用 `--identity` 和 `--known-hosts` 指定本地文件。需要可运行发布脚本的主机管理账号。

也可以单独配置 Actions 直连 SSH。配置环境后执行以下流程，已配置 `DEPLOY_HOST` 时不再需要手动运行本地命令。

1. 在个人仓库创建 `production` 环境，指定仓库所有者为唯一必审人，禁止管理员绕过，仅允许 `main` 分支。个人维护者需要允许自己审核手动发起的申请。
2. 在主机上将 `cinema-release` 安装为只允许受信管理员修改的可执行文件，例如 `/usr/local/sbin/cinema-release`。发布用户需能操作 Docker 和读取部署配置，此权限很高。使用独立密钥，在该用户的 `authorized_keys` 为对应公钥添加 `restrict,command="/usr/local/sbin/cinema-release"` 前缀。不要给该密钥交互式 shell。
3. 只在 `production` 环境配置 `DEPLOY_HOST`、`DEPLOY_USER`、`DEPLOY_KEY`、`DEPLOY_KNOWN_HOSTS`，可选 `DEPLOY_PORT`（默认 22）。通过可信渠道核对 SSH 主机指纹。不得在仓库、工作流参数、聊天或日志中粘贴私钥。
4. 所有者在 Actions → Cinema → Run workflow 选择 main 并勾选部署。检查测试和提交，核实待发布内容后，在 Review deployments 审核。未审批时不会进入发布任务。工作流再次检查分支与审核策略，校验镜像包摘要并通过 SSH 传输。

发布脚本要求 `/opt/cinema/.env` 和已运行的实例，保留 `cinema:previous`。如果切换后健康检查失败会尝试切回上一版。请监控磁盘中的旧镜像，不要在播放期间随意清理。手工回滚前先确认数据库兼容性。

```sh
cd /opt/cinema
CINEMA_IMAGE=cinema:previous docker compose up -d --no-deps --wait transfer cinema
docker tag cinema:previous cinema:local
```

## 备份和恢复

先暂停任务并停止写入。备份 `.env`、Compose、网关配置、证书、`state`、`jellyfin/config`、家庭片库和需要保留的暂存文件。备份应加密并存放在独立位置。无需备份运行套接字或缓存。恢复时停服，恢复同一时点的数据、目录属主、权限和对应版本的镜像，在回环地址验证后再恢复外部访问。

# Maverick 本机入门与排障

**先运行本机自检，暂时不需要服务器。** 自检会在本机启动临时客户端、服务端和测试目标，结束时关闭它们。它不改系统代理、DNS 或路由，也不会接管其他应用的流量。

Maverick 仍是实验性隐私代理。这里的自检、导入和离线检查都不能证明真实网络可用，也不能证明匿名性。

想了解本轮修复、实际速度和还没验证的部分，请看[单连接传输与拥塞恢复](TRANSPORT_1_7.zh-CN.md)、[1.6 系列测量](TRANSPORT_1_6.zh-CN.md)和[前四阶段本机验证记录](LOCAL_RESULTS.zh-CN.md)。

## 先认清手上的版本

| 手上的程序 | 可用范围 |
|---|---|
| [1.7.0 正式版](releases/v1.7.0.md) | 沿用 1.6.2 配置。H2 和 H3 减少数据复制。多路大文件和 UDP 共用 H3 连接时，macOS 和 Linux 都会在拥塞时暂缓大块发送。macOS 的 IPv4 服务端可在同一端口多用一个 UDP 套接字，启动时会短暂允许[端口复用](NATIVE_UDP_AND_SELECTION.md#macos-ipv4-server-sockets)。建议两端一起升级。 |
| [1.6.2 正式版](releases/v1.6.2.md) | 沿用 1.6.1 配置。在往返很快且上传繁忙时，macOS H3 客户端会给服务端更多时间接收数据。使用原生 UDP 仍可能丢包 |
| [1.6.1 正式版](releases/v1.6.1.md) | 沿用 1.6.0 配置。服务端转发请求、客户端交付回复时都能暂存更多原生 UDP 数据。升级两端才能同时获得两项改进 |
| [1.6.0 正式版](releases/v1.6.0.md) | 沿用 1.5.0 配置。新增两端 UDP 收发与等待统计，改善文件传输与小请求并发时的调度 |
| [1.5.0 正式版](releases/v1.5.0.md) | 沿用 1.4.0 配置。服务端可以分别观察收包排队、原生 UDP 和连接结束后的 QUIC 统计 |
| [1.4.0 正式版](releases/v1.4.0.md) | H3 可以让多个 TCP 和 UDP 目标共用加密连接，保留预发布版的配置交接和诊断功能 |
| 已发布的 1.3.3 | H2、H3、自动选择、受保护 H2、私有 YAML、旧版链接和本机自检 |
| [1.4.0-beta.1 预发布版](releases/v1.4.0-beta.1.md) | 新增精简模板、便携链接与二维码、隐私范围说明和连接报告，改进传输和 UDP 启动排队 |
| 仅支持 H2 的源码构建 | 生成配置时加 `--h2`，跳过需要 H3 的命令 |

下文以 1.7.0 为例。同一平台的三个文件应来自同一版本。请使用新目录，保留原有程序和配套配置。1.4.0 以前的正式版无法读取 `advanced.h3_pool_size`，一般不需要手动添加。

1.7.0 发布前，macOS 和 Linux 各通过 540 个兼容、升级和恢复用例，覆盖 1.2.0 至 1.2.8、1.3.0 至 1.3.3、1.4.0、1.5.0、1.6.0、1.6.1 和 1.6.2。检查范围不代表这 18 个版本都会继续收到修复。回退时请使用当初配套保存的程序和私有配置。

## 第一次下载正式版

打开 [GitHub 的 v1.7.0 正式发布页](https://github.com/ilhaformosa/maverick/releases/tag/v1.7.0) 并展开 Assets。按下表选择文件名中间的系统标记。把同一平台的 `.tar.gz` 安装包、`.tar.gz.sha256` 校验文件和 `.cdx.json` 软件成分清单放进一个新目录。跳过 Source code 源码包。

| 电脑 | 文件名中的系统标记 |
|---|---|
| Apple 芯片的 Mac | `aarch64-apple-darwin` |
| Linux x86_64 | `x86_64-unknown-linux-gnu` |

在下载目录打开终端。下面的命令只核对文件，不运行程序。请保持下载的文件名不变。

```sh
case "$(uname -sm)" in
  "Darwin arm64") target=aarch64-apple-darwin ;;
  "Linux x86_64") target=x86_64-unknown-linux-gnu ;;
  *) target= ;;
esac
if [ -n "$target" ]; then
  base="maverick-1.7.0-pilot-$target"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$base.tar.gz" "$base.tar.gz.sha256" "$base.cdx.json"
  else
    sha256sum "$base.tar.gz" "$base.tar.gz.sha256" "$base.cdx.json"
  fi
else
  echo "没有适用的预编译包"
fi
```

对照发布页上三个文件各自的 SHA-256 摘要。每一行开头的 64 位字符都必须与对应文件一致。缺文件、看不到摘要或结果不符时，请先停下。匹配表示文件与发布页一致，不能独立证明发布者身份。若已有可信且含有 [1.7.0 摘要清单](releases/v1.7.0.manifest) 的源码仓库，还可[检查包结构和依赖清单](DEPLOYMENT.md#check-downloaded-files-before-extraction)。

确认一致后，在同一个终端解压到新目录。若有报错或系统阻止运行，请停在这一步，保留原安装和系统安全设置。

```sh
mkdir -m 700 maverick-1.7.0 &&
tar -xzf "$base.tar.gz" -C maverick-1.7.0 &&
cd maverick-1.7.0/maverick-pilot &&
./maverick version
```

第一行应显示 `maverick 1.7.0`。继续使用这个终端。

## 第一步，在本机验证程序

已有可信的 1.7.0 程序时，在程序所在目录打开终端，执行下面这行。

```sh
cli="$PWD/maverick"
```

从源码构建时，在项目根目录改用下面这组命令。需要已安装的 Rust 工具链和本机构建依赖。加上 `--offline` 后只使用本机缓存，缺少依赖时构建会停止。

```sh
cargo build --offline --locked --release --target-dir target -p maverick-cli --features experimental-h3 &&
cli="$PWD/target/release/maverick"
```

在同一个终端执行自检。第一条测试 H2，第二条测试 H3。

```sh
"$cli" user-smoke &&
"$cli" user-smoke --quiche-h3
```

每次都应看到三行 `PASS`。

| 输出 | 证明了什么 |
|---|---|
| `wrong_credential_rejected` | 程序观察到了错误凭据被服务端拒绝 |
| `correct_credential_roundtrip` | 正确凭据能让 TCP 测试数据完整返回 |
| `udp_session_roundtrip` | UDP 会话完成了收发，目标能独立回复 |

缺少某一项时先停在这里。只做本机验证，到这一步就可以结束。

## 第二步，练习生成与核对配置

继续使用同一个终端。下面的命令创建一个只有自己能访问的新目录。目录已存在时会停止，避免覆盖旧文件。练习目录里也会生成真实的随机凭据，请妥善保管。

```sh
mkdir -m 700 "$HOME/maverick-practice" &&
cd "$HOME/maverick-practice" &&
"$cli" gen-config &&
"$cli" check-config --kind client -c client.generated.yaml --check-local --explain --privacy &&
"$cli" check-config --kind server -c server.generated.yaml --check-local --explain &&
"$cli" check-pair --client client.generated.yaml --server server.generated.yaml
```

生成的两份文件分别交给客户端和服务端。不要把服务端文件交给普通客户端。里面的示例地址和证书路径需要在获准部署时另行填写。这一步不会启动服务，也不会测试示例地址。

| 选择 | 适合什么情况 |
|---|---|
| 默认自动模式 | 新连接优先尝试 H3，符合回退条件时用 H2。凭据或证书失败会停止。 |
| `gen-config --h2` | 大量短 TCP 请求，或只提供 H2 的环境。UDP 走可靠通道。 |
| `gen-config --quiche-h3` | 需要原生 UDP，且已确认两端支持 H3。原生 UDP 可能丢包或乱序。 |
| 受保护的 H2 转发 | 中间节点需要终止外层 TLS 时使用。还要检查源站名称、证书和指纹，见[配置方法](../CONFIG.md#origin-pinned-end-to-end-h2)。 |

默认只打开本机 SOCKS 入口。HTTP CONNECT 和本地 DNS 转发默认关闭。应用把域名交给代理时由服务端解析。应用提前自行完成的域名查询不受代理保护。服务端仍能看到目的地和应用本身没有加密的内容。

`private` 模式不会自动接管系统流量。`stable` 是配置选项，不能用来判断软件是否适合生产环境。网络运营商仍可观察连接时间和流量。中间节点终止外层加密时，只有启用并验证了受保护 H2 的内层加密，才能对它隐藏代理认证和目标信息。访问网站时请继续用 HTTPS。参阅[各方能看到什么](../README.md#who-can-see-what)。

## 第三步，练习交接和恢复

两边都使用 1.7.0 时，可以在刚才的练习目录里完成一次交接。导出产生一份链接和一份私有凭据。先模拟导入，确认通过后再写文件。

```sh
"$cli" config-uri export --portable --client client.generated.yaml \
  --credential-file transfer.credential --output transfer.uri &&
"$cli" config-uri import --uri - --credential-file transfer.credential \
  --output restored.yaml --dry-run < transfer.uri &&
"$cli" config-uri import --uri - --credential-file transfer.credential \
  --output restored.yaml < transfer.uri &&
"$cli" check-pair --client restored.yaml --server server.generated.yaml
```

- `transfer.credential` 含明文凭据。链接或二维码也含服务器和用户标识。都要保密，分开传递，并单独确认来源。
- 每次导出有独立编号。误用了上次的凭据文件时，重新找到同一次导出的两个文件。无法确认时用新文件名重做整次导出。
- 需要二维码时，将导出命令中的 `--output transfer.uri` 换成 `--qr`，同时换一个新的凭据文件名。请用可信的本地工具扫码，不要上传给在线解码网站。
- 自定义证书信任文件需要单独交付。已修改本地监听、超时、连接上限、凭据轮换等高级设置时，保留原始私有 YAML。详见[便携交接规则](../CONFIG.md#portable-client-handoff)。

预览旧版 v1 链接时，1.7.0 会隐藏凭据编号、密钥和证书指纹。服务器地址和路径仍会显示，请勿公开预览截图。

## 怎样记录首次试用

首次试用可以在第三步结束。请记录版本、系统类别、总用时和最先卡住的步骤。分别记录 H2 和 H3 是否各有三项通过、恢复后的配置能否配对，以及期间是否需要他人协助。需要求助时只给出步骤和错误类别，保留原始文件和日志在本机。程序不会自动提交这些记录。

能独立完成以上练习，说明这个人能在这台设备上完成本机安装和配置交接。异机扫码、真实线路和实际应用访问需要另外验证。

## 如何判断一次连接是否成功

有自己的可用配置并获准连接后，才使用实际客户端命令。下面的 `client.yaml` 指已经配置好的文件。不要对练习模板执行这一步。

```sh
"$cli" client -c client.yaml --diagnose-tcp --diagnose-udp --report connection.json
```

让需要代理的应用显式使用本地入口，完成一次请求后按 Control-C 正常退出。报告会写入一个新文件。每次选用新文件名。强制终止可能来不及写报告。

| 遇到的情况 | 下一步 |
|---|---|
| 本地已监听，但没有接入记录 | 检查应用是否选择了正确的代理入口和端口。 |
| `tls` | 核对服务端名称、信任链、证书有效期和指纹。请保留证书检查。 |
| `handshake` | 核对凭据、启用时间和双方配置。握手未完成有多种可能原因。 |
| `proxy_timeout` | 选择或建立底层连接时用完了等待时间。 |
| `handshake_timeout` | 底层连接已就绪，代理握手尚未完成。也可能在等待可用的传输名额。 |
| `target_timeout` | 代理握手已完成，但在剩余时间内没有收到目标连接确认。 |
| `tcp.idle_timeouts` 增长 | 已接通的连接在设定时间内没有收发进展，由本机结束。 |
| `h3_pool.streams_reused` 增长 | 新请求正在沿用已有加密连接。要判断目标是否接入和回复，还需看接入计数。 |
| `h3_pool.single_stream_peers` 增长 | 对端只允许一条请求流，客户端继续为每个目标单独建连。 |
| `h3_pool.idle_replacements` 增长 | 复用的连接没有回应，客户端在原时限内尝试替换它。已发送的应用数据不会自动重放。 |
| `tcp.*_admitted` 增长 | 已连上远端目标。再看 `flows_with_reply` 是否有返回数据。只上传的应用可能没有回复。 |
| UDP 已排队但应用没有回应 | 看 `ingress_queue_full` 判断本机入口是否已满，用 `session_queue_full` 查看隧道队列。两者之和为 `queue_full`。再查 `oversize`、`session_limit`、`target_replies`、`delivered_to_socket`。排队成功只说明本机接受了数据。 |
| 换版本后失败 | 保留当前材料，使用另一个目录恢复同一套旧程序、旧配置和匹配的信任文件。再次检查配对和新连接。 |

报告只用固定类别、计数和时间，分享前仍要检查使用量和时间信息。不要分享普通日志、二维码、完整配置、私有凭据或证书私钥。更多说明见[诊断字段](../CONFIG.md#local-connection-report)、[部署与恢复](DEPLOYMENT.md)和[本机验证数据](LOCAL_VALIDATION.md)。

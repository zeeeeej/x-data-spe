# macOS 验证记录

## 2026-12-09：1.0.4 发现名称重命名循环

实机发现流量中观察到 Windows 的实例名和主机名持续递增，且 SRV 目标与 A 记录名称不一致；观察结果和独立 TCP 连通性问题见 [设备发现排查](DISCOVERY.md)。现象与上游 `mdns-sd` 的无限重命名问题一致，依赖由 `0.15.2` 升级至包含相关修复的 `0.22.1`。继续排除 loopback 广播接口，保持局域网地址语义；按设备身份聚合有效广播实例，旧名字消失时不再把新实例误判离线，并剔除过期实例的地址。

本次验证：

- Rust 常规测试 **20 个通过**，新增两项广播实例回归，覆盖改名后的迟到移除、最后实例离线、地址聚合去重、旧地址移除及不同身份隔离。
- Rust 格式检查、Clippy、release workspace 构建通过；保留更新后的 `Cargo.lock`。
- Kotlin `desktopTest` **9 个通过**，真实 UniFFI 测试包含刷新后重新发现、身份和端口保持、上传下载及 CLI 互通。
- 1.0.4 独立 App 的启动、原生库加载、mDNS 发现、CLI 配对与双向传输检查通过，使用隔离配置。
- 已核对生成的界面版本号和 App `Info.plist` 都为 `1.0.4`。产物为 `desktopApp/build/compose/binaries/1.0.4/main/app/X-Dota SPE.app`。

```bash
JAVA_HOME=$(/usr/libexec/java_home -v 17) bash ./gradlew \
  :desktopApp:desktopTest :desktopApp:createDistributable \
  -PxDotaDistributionDir=compose/binaries/1.0.4

python3 -B tests/macos_package_smoke.py \
  --app 'desktopApp/build/compose/binaries/1.0.4/main/app/X-Dota SPE.app'
```

Windows 仍需更新构建并退出旧服务后重新测试；本机未运行 Windows 构建，也未更改其防火墙。Mac→Windows TCP 51055 超时的具体原因仍待 Windows 监听和网络配置检查，不能据此宣称跨设备发现及传输已经恢复。

## 2026-12-09：1.0.3 设备管理与版本显示

- 设备列表和设置页支持删除设备，确认后撤销本机信任、取消发往该设备的任务，并清空当前浏览状态。设备在本次会话中暂时隐藏，手动刷新或重启后可重新发现在线设备；重新配对后也会重新显示。
- “刷新发现”停止旧的 mDNS 查询并清除缓存，再发起新查询，保留本机广播、接收服务和端口。初版直接重建 daemon 在同机双实例测试中未能重新发现对端，改为复用 daemon 后该回归通过。
- 侧栏和设置页显示 `1.0.3`；界面与安装包版本统一从 `gradle.properties` 的 `xDotaAppVersion` 生成，已核对打包 App 的 `Info.plist` 版本。
- Rust 常规测试 **18 个通过**，格式与 Clippy 检查通过。
- Kotlin `desktopTest` **9 个通过**：新增删除后旧请求隔离、轮询不恢复已删除设备、删除失败保留设备，以及刷新失败重试和重复点击保护。真实 UniFFI 测试验证刷新后的端口、身份、信任保持不变，重新发现对端并完成上传、下载和 CLI 互通。
- 独立 App 构建、原生库加载、mDNS 发现、CLI 配对及双向文件传输检查通过。新产物位于 `desktopApp/build/compose/binaries/1.0.3/main/app/X-Dota SPE.app`。

```bash
JAVA_HOME=$(/usr/libexec/java_home -v 17) bash ./gradlew \
  :desktopApp:desktopTest :desktopApp:createDistributable \
  -PxDotaDistributionDir=compose/binaries/1.0.3

python3 -B tests/macos_package_smoke.py \
  --app 'desktopApp/build/compose/binaries/1.0.3/main/app/X-Dota SPE.app'
```

本次验证使用隔离配置，没有替换正在运行的旧 App。使用新版本前，请从旧 App 菜单选择“退出并停止共享”。本次没有构建 Windows 安装包；两台实机的发现刷新与界面点击仍需验收。

## 2026-12-09：1.0.2 接收端空闲超时

已同步远端 Windows 适配提交 `921518a`，并保留本地 1.0.1 发送端修复。用户随后报告 Mac→Windows 在约 33% 时失败，错误为 `400 Bad Request: {"error":"upload stalled: deadline has elapsed"}`。该文本来自接收端等待下一块请求数据的 30 秒定时器，不能据此断定停顿是网络、源文件读取还是系统调度造成的。

复现与修复结果：

- 在真实 TLS 上传中先发送 1/3 数据，再暂停 35 秒。旧接收端在 **30.62 秒**失败，返回与用户完全相同的 HTTP 400 和错误文本。
- 发送端与接收端现在共用 60 秒空闲阈值。相同的 35 秒暂停测试修复后通过，接收文件内容和 SHA-256 校验通过。
- 另一个真实 TLS 测试发送 1/3 数据后持续停滞。接收端在 60 秒阈值返回 HTTP 408，包含 `1/3 bytes`，并清理临时文件。两项长时测试合计运行 **60.64 秒**。
- 新增 3 个接收逻辑测试：状态码与字节计数、空数据块不能延长期限、持续有数据时重新计算空闲期限。
- Rust 常规测试 **18 个通过**，格式与 Clippy 检查通过；macOS release 构建、Kotlin `desktopTest` **4 个通过**，已生成独立 App 1.0.2。新 App 的启动、原生库加载、mDNS 和 CLI 上传 / 下载检查通过。

日志位于 `target/checks/receiver-gap-before.log`、`receiver-gap-after.log`、`receiver-fix-rust-tests.log`、`receiver-fix-clippy.log` 和 `receiver-fix-desktop-build.log`。

这次接收阈值改动必须更新接收设备才生效。Mac→Windows 场景中，需要在 Windows 应用修复代码并重新构建、退出旧服务后运行新程序；仅替换 Mac App 不会改变 Windows 的 30 秒定时器。Windows 重启后应按界面当前端口更新手动连接和限定端口的防火墙规则。本机没有执行 Windows 新版本构建或用户 ZIP 的跨机重传；持续超过 60 秒的数据停顿仍需进一步定位。

## 2026-12-09：1.0.1 上传超时修复

修复了上传请求在等待首个响应时被固定 300 秒读取超时中断的问题。现在连接限时 10 秒，上传按连续 60 秒无新字节交给网络层判断停滞；发送完后单独等待最多 300 秒接收确认。任务增加「等待对端校验与保存」状态，等待期间可取消，错误文字完整显示并可选中复制。接收确认的长度与 SHA-256 校验保留，传输协议没有变化。

本次验证：

- Rust 常规测试 **15 个通过**，包括新增的 6 个上传回归：持续发送和延迟确认、源文件读取停滞、接收端停止读取、确认响应头 / 响应体超时、空文件 / 提前拒绝，以及等待确认时取消。网络场景使用真实 TLS 1.3、证书固定和客户端证书。
- 独立长时回归 **1 个通过，耗时 306.40 秒**：生产上传客户端和上传流程向本机 TLS 测试接收端持续发送 153 个数据块，接收字节数完整。测试专门验证超过原 300 秒限制，使用限速生成的数据，不作为 Windows 磁盘写入或吞吐量基准。
- Rust 格式检查、Clippy `--workspace --all-targets -- -D warnings`、release workspace 构建通过。
- Kotlin `desktopTest` **4 个通过**，包括真实 UniFFI 互通。
- CLI 配对 / 上传 / 下载回归通过；新版打包 App 的启动、动态库加载、mDNS、配对及 CLI 上传 / 下载检查通过。
- `hdiutil verify` 校验新版 DMG 有效。

为保留当前运行的旧 App，本次使用独立输出目录：

```bash
JAVA_HOME=$(/usr/libexec/java_home -v 17) bash ./gradlew \
  :desktopApp:desktopTest :desktopApp:packageDmg \
  -PxDotaDistributionDir=compose/binaries/1.0.1

bash scripts/rust.sh test -p x-dota-spe-core \
  upload_can_run_longer_than_five_minutes -- --ignored --nocapture

python3 -B tests/macos_package_smoke.py \
  --app 'desktopApp/build/compose/binaries/1.0.1/main/app/X-Dota SPE.app'
```

新 App 位于 `desktopApp/build/compose/binaries/1.0.1/main/app/X-Dota SPE.app`，DMG 位于 `desktopApp/build/compose/binaries/1.0.1/main/dmg/X-Dota SPE-1.0.1.dmg`。先从旧 App 菜单选择「退出并停止共享」，再启动新版本；关闭窗口仍会保留旧后台服务。

日志位于 `target/checks/timeout-fix-*.log` 和 `target/checks/upload-over-five-minutes.log`。本次未操作用户的 Windows 文件或替换运行中的旧 App；原 ZIP 的 Mac→Windows 实机重传仍需用新版本确认。

## 2026-12-08：首次构建

验证日期：2026-12-08。环境为 macOS arm64、项目本地 Rust 1.88.0、JDK 17、Gradle 8.13。之前阻塞构建的网络和本地 socket 限制已解除，以下结果均来自实际编译和执行。

### 构建产物

| 产物 | 位置 | 验证 |
| --- | --- | --- |
| CLI | `target/release/x-dota-spe` | Mach-O arm64，真实双实例互传通过 |
| UniFFI 动态库 | `target/release/libx_dota_spe_ffi.dylib` | Mach-O arm64，真实 Kotlin/JNA 加载通过 |
| 独立 App | `desktopApp/build/compose/binaries/main/app/X-Dota SPE.app` | 内置 Java 运行时，启动及 CLI 互通通过 |
| DMG | `desktopApp/build/compose/binaries/main/dmg/X-Dota SPE-1.0.0.dmg` | `hdiutil verify` 校验通过 |

安装包约 74 MiB，App 约 136 MiB。未配置 Developer ID 签名和公证。

### 已通过的检查

- Rust release workspace 构建、`cargo fmt --all -- --check`、Clippy `--workspace --all-targets -- -D warnings`。
- Rust 常规测试 9 个：CLI 参数树；路径校验、Unicode、符号链接拒绝、无覆盖提交与临时文件清理；真实 TLS 配对 / 浏览 / 上传 / 下载 / 只读 / 同名拒绝 / 撤销；配对拒绝；服务实例互斥；校验失败和中断清理。
- 显式执行的大文件测试 1 个：通过真实 TLS 下载 **4 GiB + 17 字节**，校验完成并核对接收文件长度。debug 测试耗时约 400 秒；这不是网络吞吐量基准，也没有据此宣称两台设备性能。
- `tests/cli_smoke.py`：两个真实 CLI 服务完成配对、中文文件名、多文件和空文件传输、同名保护、撤销后拒绝访问。
- Gradle `desktopTest`：4 个测试通过。3 个共享状态 / 协议模型测试；1 个真实 UniFFI 测试启动两个 Kotlin `DesktopBackend`，验证配对、上传、下载、撤销，以及服务运行时独立 CLI 使用同一身份上传。使用实际生成的绑定与动态库。
- Gradle `packageDmg`：独立 App 和 DMG 均生成成功。
- `tests/macos_package_smoke.py`：直接启动 App 内的原生启动器，使用内置 Java 运行时和 Rust 动态库。独立 CLI 能通过 mDNS 发现 App，完成身份检查、配对和 2 MiB 中文文件上传 / 下载，逐字节比较一致。配对批准通过同配置 CLI 完成，不作为界面点击验收。
- `hdiutil verify`：DMG 所有校验和有效。

测试均使用隔离身份和自建文件。没有修改默认 App 配置、用户共享目录或全局 Rust 安装。

### 构建中修复的问题

- 为 Rust 1.88 启用兼容版本解析并生成 `Cargo.lock`，避免选择要求更新编译器的依赖。
- UniFFI 生成器显式使用项目本地 Cargo / Rustup，避免读取 lockfile 时误用系统 Rust 1.69。
- UniFFI 异常载荷字段改为 `detail`，消除生成 Kotlin 代码与 `Throwable.message` 的属性冲突。
- macOS 安装包版本设为 `1.0.0`，满足打包器正整数主版本要求。
- Gradle 复用已有安装与只读依赖缓存，构建缓存和新增下载留在项目中。

### 复现

```bash
# 工具链准备、Rust 构建 / 测试 / Clippy、CLI 测试、桌面测试、DMG
bash scripts/build-macos.sh

# 独立 App 检查：需要图形会话，会短暂显示 App 窗口并在结束后关闭
python3 -B tests/macos_package_smoke.py

# 大文件检查：至少预留 10 GiB 空间，默认常规测试跳过此项
bash scripts/rust.sh test -p x-dota-spe-core --test integration \
  transfers_more_than_four_gibibytes -- --ignored --nocapture

hdiutil verify 'desktopApp/build/compose/binaries/main/dmg/X-Dota SPE-1.0.0.dmg'
```

构建日志位于 `.tools/build-logs/`。本次最终桌面、打包 App 和大文件检查日志分别为 `target/checks/desktop-build.log`、`target/checks/package-smoke.log`、`target/checks/large-file-test.log`。Gradle 测试报告位于 `desktopApp/build/reports/tests/desktopTest/index.html`。

### 尚需实机验收

- 两台 Mac 在实际 Wi-Fi 网络下发现及 CLI↔App、App↔App 双向互传；当前验证的两端均运行于同一台 Mac。
- 系统首次局域网授权、防火墙、路由器客户端隔离场景。
- 界面文件选择、手动批准 / 拒绝、关闭窗口留在菜单栏、明确退出停止服务。
- 断网、接收端磁盘耗尽、系统文件权限拒绝，以及传输中的取消和重试交互。
- 分发签名、公证及从另一台 Mac 下载 DMG 后的安装体验。

Android 和 BLE 尚未实现或验收。

# Windows 验证记录

2026-12-09 在 Windows x64 上使用 Rust 1.88.0 GNU、MSYS2 MinGW64、JDK 17、Gradle 8.13 和 WiX Toolset 3.14 完成构建。

- Rust 常规测试 10 项通过，覆盖中文路径、拒绝 junction、同名保护、失败后临时文件清理和 TLS 双向传输。需手动运行的 4 GiB 大文件测试已跳过。
- Gradle `desktopTest` 4 项通过，覆盖共享界面状态和真实的 Kotlin、JNA、Rust、CLI 配对及双向传输。
- `createDistributable` 生成独立程序，`packageMsi` 生成按用户安装的 `desktopApp/build/compose/binaries/main/msi/X-Dota SPE-1.0.0.msi`，大小约 66 MiB，签名状态为未签名。
- `msiexec /a` 成功将最终 MSI 解包到项目测试目录。针对包内 `X-Dota SPE.exe` 的启动检查通过，主窗口可响应，CLI 通过回环地址读取到一致的 Windows 设备身份。检查使用打包的运行时和隔离配置。
- 用户确认 Windows 与另一台 Mac 在实际局域网内可以传输文件。测试使用手动 IP:端口连接，Windows 在专用 WLAN 上为该 Mac 配置了限定来源地址、程序和当前服务端口的入站规则。

Windows 服务端口在启动时由系统分配。重启后，使用界面显示的当前端口，并同步更新限定端口的防火墙规则。跨设备 mDNS 自动发现待单独验收。

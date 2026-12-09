# X-Dota SPE

局域网文件传输：Rust 核心与 CLI，Kotlin Multiplatform / Compose 桌面界面。
桌面端支持 **macOS Apple Silicon** 和 **Windows x64**。Android 和 BLE 尚未交付。

已生成 macOS arm64 CLI、动态库、独立 App 和 DMG，并通过真实 Kotlin/Rust 互通、打包 App 启动、同机 mDNS 发现及上传下载验证。具体结果及两台实机待验收项目见 [验证记录](docs/VALIDATION.md)。

## 首期行为

- 发现同网运行 X-Dota SPE 的设备，支持“刷新发现”，也可手动输入 `IP:端口`。
- 设备列表支持删除；已配对设备同时撤销本机信任并取消发往它的任务。在线设备在刷新或重启后可重新出现。
- 首次两端核对完整 SHA-256 证书指纹，接收端批准后保存信任。后续使用证书固定与双向 TLS 1.3。
- 共享目录默认只读；可逐项允许上传。没有默认共享目录。
- 浏览共享目录及子目录，多选普通文件上传、下载；最多两个本地主动传输任务并发。
- 进度、速度、取消、失败重试；SHA-256 校验成功后才发布接收文件。同名文件拒绝覆盖。
- 关闭窗口后继续在 macOS 菜单栏或 Windows 系统托盘运行；从应用菜单或托盘菜单明确退出才停止。
- 不包含目录递归传输、续传、远程删除、开机启动、云服务或账号。

“Wi-Fi”使用已有 IPv4 局域网，也兼容同一局域网内的有线设备。双方必须运行本应用或 CLI 服务；不会扫描任意设备的文件系统。首期自动发现连接不支持仅 IPv6 的网络。

## 构建与运行

### macOS Apple Silicon

需要 macOS arm64、Xcode Command Line Tools、JDK 17、Python 3，以及可访问 Rust / Maven / Gradle 下载服务的网络。
下载的依赖和工具链安装在项目 `.tools/` 下，不修改全局 Rust 或 shell 配置。Gradle 可复用本机已有的 8.13 安装和只读依赖缓存，新下载和锁文件仍写入项目。

在允许访问下载服务和创建本地网络端口的终端中，一条命令完成工具链准备、Rust 编译和测试、CLI 互传测试、桌面测试及 DMG 打包：

```bash
bash scripts/build-macos.sh
```

脚本自动选择已安装的 JDK 17，也可通过 `X_DOTA_JAVA_HOME` 指定；每步输出保存在 `.tools/build-logs/`，某一步失败会立即停止。重新运行会复用项目内已有工具链和构建缓存。以下命令用于分别运行各步骤：

```bash
bash scripts/bootstrap.sh
bash scripts/rust.sh build --release --workspace
bash scripts/rust.sh test --workspace

# JAVA_HOME 指向已有 JDK 17；不需要重新安装系统 Java。
JAVA_HOME=/path/to/jdk17/Contents/Home bash ./gradlew :desktopApp:run

# 生成独立应用和 DMG
JAVA_HOME=/path/to/jdk17/Contents/Home bash scripts/package-macos.sh
```

产物位置：

- CLI：`target/release/x-dota-spe`
- Rust 动态库：`target/release/libx_dota_spe_ffi.dylib`
- App：`desktopApp/build/compose/binaries/main/app/X-Dota SPE.app`
- DMG：`desktopApp/build/compose/binaries/main/dmg/X-Dota SPE-1.0.4.dmg`

Gradle 构建会先编译 Rust、运行 UniFFI 生成 Kotlin 绑定，然后把动态库放进 JNA 的 `darwin-aarch64` 资源目录。绑定文件不手工维护。App 包含 Java 运行时。首期打包配置未包含 Developer ID 签名和公证，不是商店发行包。

Rust 工具链锁定为 1.88.0，Kotlin 为 2.2.21，Compose 为 1.8.2，Gradle 为 8.13，UniFFI 为 0.29.4。已保留真实解析生成的 `Cargo.lock`；Cargo 配置优先选择与当前 Rust 兼容的依赖版本。桌面安装包版本为 `1.0.4`，统一由 `gradle.properties` 的 `xDotaAppVersion` 生成界面版本号和打包版本；Rust crate 版本仍为 `0.1.0`。

若旧 App 正从构建目录运行，可以指定独立输出目录：`bash ./gradlew :desktopApp:createDistributable -PxDotaDistributionDir=compose/binaries/1.0.4`。此时 App 在 `desktopApp/build/compose/binaries/1.0.4/main/app/` 下，避免覆盖运行中的旧 App。需要 DMG 时将任务改为 `:desktopApp:packageDmg`。

### Windows x64

本次构建使用 Windows x64（Windows 10 或更新版本）、x64 JDK 17（含 `jpackage`）、WiX Toolset 3 和 Rust 1.88.0（`x86_64-pc-windows-gnu`）。将 MSYS2 MinGW64 和 WiX 的 `bin` 目录加入 `PATH`。

配置 `JAVA_HOME` 和 `PATH` 后，在项目根目录打开 x64 PowerShell，运行下面的命令。

```powershell
.\scripts\build-windows.ps1
```

也可使用 `-JavaHome`、`-MingwBin` 和 `-WixBin` 指定已有工具路径。脚本优先使用项目 `.tools` 内的 Rust 或当前 `PATH` 中的 Cargo，复用本机 Gradle 8.13 或将校验过的 Gradle 下载到 `.tools`。脚本会运行 Rust 和桌面互通测试，再生成包含 Java 运行时与 Rust DLL 的按用户安装的 MSI。直接安装此包无需单独安装 Java、Rust 或 WiX。

- MSI 安装包位于 `desktopApp/build/compose/binaries/main/msi/X-Dota SPE-1.0.4.msi`。
- 独立程序位于 `desktopApp/build/compose/binaries/main/app/X-Dota SPE/X-Dota SPE.exe`。
- CLI 位于 `target/release/x-dota-spe.exe`。

用下面的命令验证打包程序的窗口和本地服务。

```powershell
.\tests\windows_package_smoke.ps1
```

使用 `-Launcher` 可验证从 MSI 安装或提取出的程序。测试使用隔离的配置，结束后关闭测试进程。

## CLI 双设备示例

命令名均为 `x-dota-spe`，以下假设已加入 PATH。`--profile` 是独立配置目录，`--device-name` 在首次创建身份时生效。App 和 CLI 默认共享同一配置。

设备 B：

```bash
x-dota-spe --device-name "B 的 Mac" share add /path/to/shared --name Shared --writable
x-dota-spe serve
```

服务启动时输出端口和本机身份；另一个终端可运行 `x-dota-spe identity` 查看指纹。

设备 A：

```bash
x-dota-spe discover --seconds 5
x-dota-spe inspect 192.168.1.20:52680
x-dota-spe pair 192.168.1.20:52680 --fingerprint <B的完整64位指纹>
```

在 B 的另一个终端确认请求，必须对照 A 的 `identity` 输出核对完整指纹：

```bash
x-dota-spe pending
x-dota-spe approve <request-id> --fingerprint <A的完整64位指纹>
```

A 配对成功后：

```bash
x-dota-spe peers
x-dota-spe shares --peer <B-id>
x-dota-spe ls --peer <B-id> --share <share-id> ""
x-dota-spe upload --peer <B-id> --share <share-id> ./one.txt ./two.txt
x-dota-spe download --peer <B-id> --share <share-id> --output ./downloads one.txt two.txt

# 单个文件可指定新文件名，解决同名冲突
x-dota-spe upload --peer <B-id> --share <share-id> --as one-new.txt ./one.txt

# 地址变化且 mDNS 不可用时，显式覆盖地址；证书仍必须匹配
x-dota-spe ls --peer <B-id> --address 192.168.1.21:52680 --share <share-id>
x-dota-spe unpair <B-id>
```

若 A 也要接收 B 的浏览或上传，A 还需要运行 App 或 `serve` 并配置共享目录。每个配置只允许一个服务实例，但其他 CLI 客户端命令可以并行运行。

其他命令：`share list`、`share remove <id>`、`share access <id> --writable`、`share access <id>`（恢复只读）、`reject <request-id>`。
加 `--json` 后 stdout 为 JSON，诊断信息写入 stderr。传输命令失败返回非零退出码；Ctrl-C 取消传输。

## 桌面使用

1. 两台电脑打开 App，在“本机共享与设置”添加允许访问的文件夹。
2. 从设备列表选择另一台电脑，核对指纹并在两端确认。
3. 选择共享目录。点击文件夹进入，多选文件后下载，或选择本机文件上传。
4. 在底部查看传输任务、取消或从头重试。完成上传后可点击“刷新”更新目录。

设备区的“刷新发现”会重新搜索局域网，保留本机接收服务和端口。每个设备旁的“删除”会先显示确认；已配对设备删除后，需要重新配对才能再次连接。删除不影响双方已保存的文件，在线设备在手动刷新或重启 App 后可能再次出现。侧栏底部和“本机共享与设置”均显示当前 App 版本。

新目录默认只读。App 的单文件下载保存对话框允许选择新文件名；上传保留源文件名。同名上传失败时，可使用 CLI 的 `--as` 指定新名称。

上传持续有进展时没有 5 分钟总时限；连续 60 秒没有发送新数据才判为停滞。进度到 100% 后会显示「等待对端校验与保存」，收到有效确认才显示完成。确认最长等待 5 分钟；如果确认超时，请先检查接收目录是否已有该文件再重试。失败文字可以选中复制。

若出现 `peer returned 400 ... upload stalled: deadline has elapsed`，这是旧接收端连续 30 秒没有收到下一块数据。1.0.2 将接收阈值统一为 60 秒，真正停滞时返回 HTTP 408 和已接收/总字节数。Mac→Windows 上传时，需要更新 Windows 接收程序才能生效；只更新 Mac 无法改变旧 Windows 的阈值。这个修改允许短暂停顿恢复，不能修复持续断网或持续读盘阻塞。Windows 重启后请按当前服务端口更新连接地址和限定端口的防火墙规则。

默认配置在 macOS 为 `~/Library/Application Support/x-dota-spe/default`，在 Windows 为 `%APPDATA%\x-dota-spe\default`。使用 `X_DOTA_SPE_PROFILE` 和 `X_DOTA_SPE_NAME` 可给 App 指定独立身份，适合同机测试。macOS 的配置目录权限为 `0700`，包含私钥的配置文件为 `0600`；Windows 配置继承用户配置目录的访问权限。请勿复制该配置给另一台设备或把它加入版本库。

## 验证

```bash
bash scripts/check.sh
python3 -B tests/cli_smoke.py

# 需要 macOS 图形会话；会短暂打开构建好的 App，检查发现、配对和双向传输
python3 -B tests/macos_package_smoke.py

# 大于 4 GiB 的传输测试；至少预留 10 GiB 磁盘空间
bash scripts/rust.sh test -p x-dota-spe-core transfers_more_than_four_gibibytes -- --ignored

# 超过 5 分钟的真实 TLS 慢速上传回归，约需 306 秒
bash scripts/rust.sh test -p x-dota-spe-core upload_can_run_longer_than_five_minutes -- --ignored

# 真实接收端回归：35 秒停顿后恢复、60 秒持续停滞清理；约需 61 秒
bash scripts/rust.sh test -p x-dota-spe-core --test integration upload_ -- --ignored
```

Rust / CLI 测试数据使用 `target/`，Kotlin 原生互通测试使用 `desktopApp/build/`；打包 App 测试的独立配置和临时文件位于 `~/Documents/tmp/x-dota-spe/`。测试结束清理自身夹具，不使用默认身份或用户共享目录。真实 TLS 回环传输、Kotlin 两实例互通、CLI↔打包 App、同机 mDNS 和 4 GiB + 17 字节下载均已通过；两台 Mac 的实际 Wi-Fi 互传、界面操作和系统授权仍需实机验收。

如果找不到设备，请确认双方处于同一局域网、应用已启动、系统允许局域网访问和入站连接。路由器的客户端隔离可能阻断设备互访；mDNS 被过滤但单播可达时可使用手动地址。

1.0.4 升级发现库到 `mdns-sd 0.22.1`，修复旧库在网络变化、多地址环境中可能出现的无限名称重命名，并避免旧广播名称移除时把仍在线的同一设备误标离线。Mac 和 Windows 均需退出旧服务并更新。若手动 IP 连接也超时，还需检查接收端当前 TCP 端口和防火墙；详见 [设备发现排查](docs/DISCOVERY.md)。

## 结构与后续平台

`crates/` 包含 Rust 核心、CLI 和 UniFFI；`desktopApp/` 的 `commonMain` 包含共享界面、数据模型及 `TransferBackend`，`desktopMain` 包含 UniFFI 与系统文件选择器适配。

网络协议详见 [协议说明](docs/PROTOCOL.md)。Android 后续需 NSD、SAF 授权 URI / 文件描述符适配及生命周期管理，不能把手机文件假设为桌面绝对路径。BLE 后续接入独立发现和传输适配，本期没有 BLE 实现。

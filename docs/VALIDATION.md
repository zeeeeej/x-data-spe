# macOS 验证记录

验证日期：2026-12-08。环境为 macOS arm64、项目本地 Rust 1.88.0、JDK 17、Gradle 8.13。之前阻塞构建的网络和本地 socket 限制已解除，以下结果均来自实际编译和执行。

## 构建产物

| 产物 | 位置 | 验证 |
| --- | --- | --- |
| CLI | `target/release/x-dota-spe` | Mach-O arm64，真实双实例互传通过 |
| UniFFI 动态库 | `target/release/libx_dota_spe_ffi.dylib` | Mach-O arm64，真实 Kotlin/JNA 加载通过 |
| 独立 App | `desktopApp/build/compose/binaries/main/app/X-Dota SPE.app` | 内置 Java 运行时，启动及 CLI 互通通过 |
| DMG | `desktopApp/build/compose/binaries/main/dmg/X-Dota SPE-1.0.0.dmg` | `hdiutil verify` 校验通过 |

安装包约 74 MiB，App 约 136 MiB。未配置 Developer ID 签名和公证。

## 已通过的检查

- Rust release workspace 构建、`cargo fmt --all -- --check`、Clippy `--workspace --all-targets -- -D warnings`。
- Rust 常规测试 9 个：CLI 参数树；路径校验、Unicode、符号链接拒绝、无覆盖提交与临时文件清理；真实 TLS 配对 / 浏览 / 上传 / 下载 / 只读 / 同名拒绝 / 撤销；配对拒绝；服务实例互斥；校验失败和中断清理。
- 显式执行的大文件测试 1 个：通过真实 TLS 下载 **4 GiB + 17 字节**，校验完成并核对接收文件长度。debug 测试耗时约 400 秒；这不是网络吞吐量基准，也没有据此宣称两台设备性能。
- `tests/cli_smoke.py`：两个真实 CLI 服务完成配对、中文文件名、多文件和空文件传输、同名保护、撤销后拒绝访问。
- Gradle `desktopTest`：4 个测试通过。3 个共享状态 / 协议模型测试；1 个真实 UniFFI 测试启动两个 Kotlin `DesktopBackend`，验证配对、上传、下载、撤销，以及服务运行时独立 CLI 使用同一身份上传。使用实际生成的绑定与动态库。
- Gradle `packageDmg`：独立 App 和 DMG 均生成成功。
- `tests/macos_package_smoke.py`：直接启动 App 内的原生启动器，使用内置 Java 运行时和 Rust 动态库。独立 CLI 能通过 mDNS 发现 App，完成身份检查、配对和 2 MiB 中文文件上传 / 下载，逐字节比较一致。配对批准通过同配置 CLI 完成，不作为界面点击验收。
- `hdiutil verify`：DMG 所有校验和有效。

测试均使用隔离身份和自建文件。没有修改默认 App 配置、用户共享目录或全局 Rust 安装。

## 构建中修复的问题

- 为 Rust 1.88 启用兼容版本解析并生成 `Cargo.lock`，避免选择要求更新编译器的依赖。
- UniFFI 生成器显式使用项目本地 Cargo / Rustup，避免读取 lockfile 时误用系统 Rust 1.69。
- UniFFI 异常载荷字段改为 `detail`，消除生成 Kotlin 代码与 `Throwable.message` 的属性冲突。
- macOS 安装包版本设为 `1.0.0`，满足打包器正整数主版本要求。
- Gradle 复用已有安装与只读依赖缓存，构建缓存和新增下载留在项目中。

## 复现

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

## 尚需实机验收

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

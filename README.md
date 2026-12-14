# PocScan

本地化的 POC 模板管理与批量扫描工具。Rust 重写版，Windows 单文件绿色版。

- **版本**：v1.0.1
- **平台**：Windows 10 / 11（x64）；macOS 11+（Apple Silicon / Intel 通用二进制）
- **界面**：egui / eframe（glow 后端）
- **许可**：GPL-3.0（仅第 3 版，见 [LICENSE](LICENSE)）

所有模板、任务和结果都保存在本机，不上传任何数据；除启动时向公共接口查询一次本机公网地址（仅用于界面显示）外，不做任何联网通信。

## 特性

| 能力 | 说明 |
| --- | --- |
| POC 模板库 | 导入目录 / 单个 YAML，按 ID 与严重级别去重入库，支持关键字搜索与严重级别筛选 |
| 模板编辑器 | 等宽编辑、YAML 校验、语法检查与保存入库 |
| 多协议扫描 | raw HTTP 请求、请求路径与变量渲染，`https` / `http` 自动展开 |
| 匹配器 | `word` / `regex` / `binary` / `size` / `status` / `dsl`，支持 `condition` 组合与取反 |
| 提取器 | `regex` / `kval` / `json` / `dsl`，多结果落表 |
| DSL 求值 | 58 个内置函数（哈希、编解码、字符串、集合），手写解析器，**不使用 eval** |
| 带外检测 | 本机监听与自建 DNSLog 两种模式，回连记录随结果落库 |
| 限速与并发 | 全局令牌桶限速、按线程并发、超时与失败重试 |
| 代理 | HTTP / SOCKS5 代理，跟随跳转与 Cookie 复用可配 |
| 结果导出 | CSV（UTF-8 BOM）/ XLSX / DOCX |

## 下载与运行

从 [Releases](https://github.com/aliex9527/PocScan/releases) 下载 `PocScan.exe`，双击即可，无需安装、无需 .NET / VC++ 运行时。

**关于"单文件"**：程序本体就是一个 `PocScan.exe`，不写注册表、不装服务。但首次运行会在 **exe 同级目录** 生成数据文件：

```
PocScan.exe
data/
└── pocscan.db      # redb 单文件数据库：模板、扫描任务、命中结果
```

也就是说：**分发给别人时给一个 exe 就够了**；把自己积累的 POC 库一起带走时，连 `data` 目录一起复制即可。数据目录不可写时（例如放在只读盘）会自动退回到 `%TEMP%\pocscan-rs.db`，界面照常启动。

### macOS

Release 里另有 `PocScan-1.0.1-macos-universal.zip`：通用二进制（Apple Silicon + Intel），解压得到 `PocScan.app`，拖进「应用程序」即可。数据文件在 `~/Library/Application Support/PocScan/pocscan.db`。

应用没有 Apple 开发者签名（未公证），首次打开会被 Gatekeeper 拦一次：

- 右键点 `PocScan.app` → **打开** → 在弹窗里再点「打开」；或
- 终端执行 `xattr -dr com.apple.quarantine /Applications/PocScan.app`

如果只想用命令行版本，`PocScan-1.0.1-macos-universal-cli.zip` 里是不带 bundle 的裸二进制。

## 界面

左侧 7 个页面：

| 页面 | 作用 |
| --- | --- |
| POC 库 | 浏览、导入和管理本地 POC 模板 |
| POC 编辑器 | 编写、校验和调试 POC 模板 |
| 扫描任务 | 选择目标与 POC 并发起扫描 |
| 扫描结果 | 按任务查看命中详情并导出报告 |
| 配置 | 扫描参数（并发、超时、代理等） |
| 设置 | 外观、带外服务与数据管理 |
| 关于 | 版本信息、能力清单与免责声明 |

侧栏底部显示本机 IP、公网出口与当前 POC 库条数。

## 模板格式

采用 nuclei 风格的 YAML，例如：

```yaml
id: header-check
info:
  name: 响应头特征检测
  severity: info
  tags: demo,http
http:
  - method: GET
    path:
      - "{{BaseURL}}/"
    matchers:
      - type: word
        part: header
        words:
          - "Server:"
        condition: or
    extractors:
      - type: kval
        kval:
        - server
```

`pocs_demo/` 下有三个可直接导入的示例模板。

## 构建

前置条件：

1. Rust stable 工具链。本机使用 `stable-x86_64-pc-windows-gnu`，需要 `dlltool` / `ld` 在 `PATH` 中（例如 MinGW 的 `bin` 目录）：

   ```bat
   set PATH=D:\mingw64\bin;%USERPROFILE%\.cargo\bin;%PATH%
   ```

2. 工程路径必须是 **纯 ASCII**（`D:\pocscan-rs` 这样可以；含中文的路径会让 mingw 的 `ld` 失败）。

依赖全部为纯 Rust 或被 `ureq` 走 Windows 系统 API（`native-tls` → schannel），**不需要 C 编译器**。

```bat
git clone https://github.com/aliex9527/PocScan.git
cd PocScan
cargo build --release
target\release\embed_icon.exe target\release\PocScan.exe assets\app_icon.ico
```

产物为 `target/release/PocScan.exe`。图标由同仓库的 `embed_icon` 目标（`tools/embed_icon.rs`）写入：直接调 kernel32 的 `BeginUpdateResourceW` / `UpdateResourceW` 写 `RT_ICON` / `RT_GROUP_ICON`，**纯 Rust、零第三方依赖**，因此既不需要 Python，也不依赖 `windres` / `rc.exe`。`cargo build --release` 会一并编译它，只多一个 exe，不影响 PocScan 本体。

`embed_icon` 和 `win_probe` 这两个目标调 Windows API，**只能在 Windows 上编译**；其它平台请显式指定主程序：

```bash
cargo build --release --bin PocScan
```

### macOS 构建

macOS 版由 GitHub Actions 在真正的 macOS runner 上构建（本仓库 `.github/workflows/macos.yml`）：分别编 `aarch64-apple-darwin` 与 `x86_64-apple-darwin`，`lipo` 合成通用二进制，再组装 `PocScan.app`（`Info.plist` + `AppIcon.icns`，ad-hoc 签名）并上传到 Release。脚本在 `.github/scripts/make_app.sh`。

本机是 macOS 时也可以直接编：

```bash
cargo build --release --bin PocScan
```

## 命令行

```bat
PocScan.exe                       :: 正常启动界面
PocScan.exe --selftest [port]     :: 自检：本地起 HTTP 服务 + 导入样例 + 扫描 + 导出 + 带外回连
PocScan.exe --bench-import <目录> [db路径]
                                  :: 导入性能基准（含二次导入，验证文件级缓存）
```

环境变量（主要用于自动化与界面回归测试）：

| 变量 | 作用 |
| --- | --- |
| `POCSCAN_PAGE` | 启动时直接跳转的页面 key（`library` / `editor` / `scan` / `results` / `config` / `settings` / `about`） |
| `POCSCAN_THEME` | `dark` / `light` |
| `POCSCAN_TARGETS` | 预填扫描目标（换行分隔） |
| `POCSCAN_IMPORT_DIR` | 启动时自动导入的模板目录 |
| `POCSCAN_AUTOSCAN` | 设为 `1` 时导入后立即开扫 |

## 开发工具（win_probe）

界面回归用的小工具，和主程序同一个 crate、纯 Rust 零依赖，不参与 PocScan 运行时：

```bat
target\release\win_probe.exe list                          :: 列出所有可见窗口标题
target\release\win_probe.exe rect PocScan                  :: 客户区矩形 + DPI 缩放
target\release\win_probe.exe focus PocScan --max           :: 置顶 / 最大化
target\release\win_probe.exe shot out.png [x y w h]        :: 截整屏或指定区域
target\release\win_probe.exe shotwin PocScan out.png       :: 截窗口客户区（--focus 先置顶）
target\release\win_probe.exe wclick PocScan 50 137         :: 按客户区坐标点击
target\release\win_probe.exe probe PocScan 50 137 out.png  :: 连点两次后截图（防坐标漂移）
target\release\win_probe.exe icon PocScan.exe icon.png     :: 导出 exe 图标（大/小两档）
```

`title` 按「完全相同 > 以它开头 > 包含」的优先级匹配窗口标题，避免把浏览器标签页当成目标窗口。截图 PNG 用「存储型 deflate」写出，不引入压缩库，所以文件体积接近原始像素。

## 目录结构

```
src/
├── main.rs       入口、CLI 分发、窗口与图标
├── model.rs      模板解析（YAML → PocTemplate）
├── store.rs      redb 存储层（模板 / 任务 / 结果）
├── engine.rs     扫描调度：并发、限速、重试、取消
├── http.rs       HTTP 客户端封装（ureq）
├── matchers.rs   匹配器与提取器引擎
├── dsl.rs        DSL 词法 / 语法 / 求值
├── dnslog.rs     带外检测：本机监听与 DNSLog 查询
├── netinfo.rs    公网地址查询
├── report.rs     CSV / XLSX / DOCX 导出
├── theme.rs      深色 / 浅色主题
├── selftest.rs   自检与导入基准
└── ui/           7 个页面

tools/
├── embed_icon.rs  构建期把 ico 写进 exe 资源（纯 Rust，零依赖）
└── win_probe.rs   开发期界面核对：截屏 / 点击 / 窗口矩形 / DPI / 图标导出
```

## 免责声明

本工具仅用于已获得授权的安全测试、资产自查与教学演示。使用者应自行确保对目标拥有合法测试授权，并遵守所在地法律法规。因未经授权使用本工具造成的任何后果，由使用者自行承担。

## 许可证

GNU General Public License v3.0（仅第 3 版），Copyright © 2026 aliex9527。全文见 [LICENSE](LICENSE)。

可以自由使用、修改、分发（含商业用途），但**衍生作品必须以 GPL-3.0 同样开源，并向接收者提供完整源码**；分发时需保留版权与许可声明、附上许可全文。软件按「原样」提供，不附带任何担保。

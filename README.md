# FlashStart — Windows 轻量快速启动器

单文件绿色版：`flash-start.exe`（约 1.1 MB），原生 Win32 + Direct2D 自绘，无 WebView / Electron。

## 运行

双击 `flash-start.exe`。首次运行会显示主界面，创建托盘图标并默认开启开机启动（可在管理页关闭）。
再次运行不会产生第二个进程，而是唤出已运行的实例（`flash-start.exe --show`）。

## 快捷键与操作

| 操作 | 说明 |
| --- | --- |
| `Ctrl + Alt + Space` | 全局热键，唤起 / 隐藏悬浮窗（可在管理页自定义） |
| 直接输入 | 按名称、全拼、逐字首字母或英文词首匹配，如 `wx`、`weixin`、`vsc` |
| 中文输入 | 支持系统输入法（微软拼音）直接输入汉字 |
| `1`–`9` | 立即启动当前结果列表的第 1–9 项 |
| `↑` / `↓`、`PgUp` / `PgDn`、`Home` / `End` | 移动选择 |
| `Enter` | 启动选中项（管理页中为隐藏 / 恢复） |
| 鼠标单击 | 启动对应行；点击窗口外自动隐藏 |
| `Esc` | 清空搜索 → 取消编辑 / 录制 → 退出管理页 → 隐藏窗口 |
| `Ctrl + ,` 或右上角「管理」 | 进入管理页 |
| `F5` | 手动刷新索引 |

## 管理与设置

点击右上角「管理」（或托盘右键 →「管理与设置」），可进行：

- **添加程序**：多选文件（`.exe`、`.lnk`、`.url` 等），加入手动列表
- **添加网址**：输入域名或 URL（自动补全 `https://`）
- **热键**：点击后按下新组合键（需含 Ctrl / Alt / Shift / Win 或 F1–F24；`Esc` 取消）。若组合被占用会提示并恢复原热键
- **开机启动**：开关 HKCU Run 启动项
- **刷新索引**：立即重扫
- **行内操作**：设置搜索别名（留空清除）、隐藏 / 恢复自动发现项、重命名 / 删除手动项；`Delete` 键也可删除选中的手动项

## 软件自动发现

自动扫描并合并以下来源，按稳定键去重，再按拼音排序：

- 用户开始菜单、公共开始菜单（`.lnk` / `.url` / `.appref-ms`）
- 用户桌面、公共桌面
- 注册表 `App Paths`（HKLM / HKCU，含 WOW6432Node）
- `shell:AppsFolder`（UWP 应用与系统工具）

后台使用 `ReadDirectoryChangesW` 与 `RegNotifyChangeKeyValue` 监听上述位置；新增 / 删除快捷方式后约 0.65 秒防抖自动重扫，原子替换内存中的不可变快照并更新界面。启动时优先读取磁盘快照，因此热键唤起无需等待扫描。

## 数据文件

- 配置：`%APPDATA%\FlashStart\config.json`
- 索引快照：`%LOCALAPPDATA%\FlashStart\cache\index.bin`
- 图标缓存：`%LOCALAPPDATA%\FlashStart\cache\icons\<id>.bin`（30 天 / 24 MB 自动清理）
- 日志：`%LOCALAPPDATA%\FlashStart\flashstart.log`

## 性能设计

- 原生 Win32 窗口（`WS_POPUP` + `WS_EX_LAYERED`，92% 不透明）+ Direct2D / DirectWrite 自绘
- 全局热键用 `RegisterHotKey`，不安装键盘钩子
- 拼音键（全拼、逐字首字母、英文词首）在发现阶段预计算；搜索为纯切片扫描 + 增量过滤，不随使用时间累积状态
- 列表虚拟化：无论有多少条目，每帧只排版 / 绘制可见的 8（管理页 7）行
- 图标懒加载：只为当前可见行请求图标，后台线程批量提取并写入磁盘缓存
- 重扫在后台线程完成，以不可变 `Arc<Vec<Entry>>` 原子替换，UI 线程不做文件 IO

## 实测（本机 Windows Server 2019 / Windows 10 1809，x64）

- 可执行文件：1.14 MB；发现条目：200 项
- 冷启动到窗口可见：约 113 ms；私有内存约 16.6 MB，工作集约 44 MB
- `cargo test --bin flash-start`：7 项单元测试全部通过
- 已实际验证：全局热键唤起 / 隐藏、窗口失焦自动隐藏、微软拼音组合与上屏、首字母筛选、鼠标点击、`Enter` 与数字键启动、管理页添加网址 / 重命名 / 删除 / 别名检索、热键录制（`Ctrl+Alt+K` 与恢复 `Ctrl+Alt+Space`）、开始菜单新增 / 删除快捷方式自动刷新、单实例唤起

## 从源码构建

环境：Rust 稳定版（Windows GNU 或 MSVC 工具链均可），首次构建需联网下载依赖。

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cd 'D:\DouBaoWork\Flash Start'
cargo build --release
# 产物：target\release\flash-start.exe
```

依赖：`windows 0.58`、`pinyin 0.11`、`serde`、`serde_json`、`bincode`。release 已启用 `opt-level="s"`、LTO、`panic="abort"`、`strip`，并设置 Windows GUI 子系统（不显示控制台）。

## 源码结构

- `src/main.rs`：入口、单实例、托盘、热键注册、消息循环
- `src/app.rs`：应用状态、窗口消息处理、键盘 / 鼠标 / IME、编辑 / 热键录制、管理操作、后台事件分发
- `src/platform.rs`：Win32 封装（窗口、托盘、热键、单实例、开机启动、文件对话框、程序 / UWP 启动、图标生成）
- `src/discovery.rs`：软件发现、去重、拼音排序
- `src/pinyin_index.rs`：拼音键与 `SearchCache`
- `src/icon.rs` / `src/workers.rs`：图标提取与缓存、扫描 / 监听 / 图标 / 启动线程
- `src/storage.rs` / `src/model.rs`：配置、快照、模型、日志
- `src/layout.rs` / `src/render.rs`：布局常量与 Direct2D / DirectWrite 渲染

## 已知边界

- 系统工具会以系统语言显示（本机英文系统项如 `Administrative Tools` 保持英文名）
- 目录监听由系统缓冲上限限制；大量文件一次性变更时如界面未更新，可按 `F5` 或托盘「刷新索引」
- 窗口透明度固定为 92%；界面为 680×480 设计尺寸，按光标所在显示器 DPI 缩放
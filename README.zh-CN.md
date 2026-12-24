<div align="center">

# 小珑 · XiaoLong

**简体中文**　·　[English](README.md)

**陪你写代码的 Windows 桌宠**

<img src="docs/media/xiaolong.gif" width="300" alt="小珑侧耳听，伸手碰了两下自己的心形尾尖，随后闭眼揉脸">

Windows x64　·　Rust　·　原生透明窗口　·　中文 / English

[使用说明](使用说明.txt)　·　[构建与测试](#从源码构建)　·　[素材授权](ARTWORK.md)

</div>

小珑平时会追泡泡、用星光画爱心、追蝴蝶、吹樱花和打盹。Codex 开始工作时，她坐下来敲键盘。有多项任务时，头顶会展开为会话列表，等你确认的排在最前。

## 开始使用

[下载 Windows x64 便携包](https://github.com/chuyi-qqq/xiaolong-codex-pet/releases/latest)，选文件名以 `windows-x64.zip` 结尾的附件。完整解压到可写目录，双击 `xiaolong.exe`。

右键小珑，在菜单底部选 **跟随系统、简体中文或 English**。默认根据 Windows 显示语言选择中文或英文，手动选择会立即生效并保存在本机。会话标题保持原文。

从 GitHub **Code → Download ZIP** 得到的是源码，请按下方说明构建。程序包未签名。

| 想做什么 | 怎么操作 |
| --- | --- |
| 逗尾巴 | 内置小珑闲坐时，把鼠标停在粉色心形尾尖约半秒。移开鼠标再靠近可以再玩一次 |
| 点播动作 | 右键 → 动作与陪伴，第一排有侧耳听、揉揉脸和逗尾巴。她偶尔会连着做两个动作，比如睡醒后伸个懒腰 |
| 打个招呼 | 待机时在龙角上方左右扫过三次。保持日常自主动作开启、鼠标穿透关闭，挥手后等 12 秒可再试 |
| 用键盘选动作 | 右键打开菜单，方向键在格子间移动，回车或空格选中，退格键返回，Esc 关闭 |
| 看任务和用量 | 左键单击头顶栏或角色下半身。可固定详情、刷新和收起 |
| 切换深色 | 右键 → 外观与大小 → 月夜模式 |
| 和小珑互动 | 轻点头和脸、按住拖动、松开。右键 → 动作与陪伴，可点播动作 |
| 共享屏幕时隐藏信息 | 右键 → **隐私模式**，隐藏会话名、额度和 Token，再点一次恢复之前的显示选项 |
| 随 Codex 启动 | 右键 → Codex 联动 → 随 Codex 启动。确认后登记当前用户的登录监听器 |
| 只想一起打开一次 | 运行 `start-together.exe`，双启动功能面向 Windows 商店版 Codex |
| 选择安装位置 | 运行 `pet-setup.exe`，可选数据目录、安装登记和 Hook 事件转发 |
| 小珑不见了 | 检查全屏自动隐藏，左键点击托盘图标恢复。右键托盘可解锁穿透 |

<table>
<tr><th>月白 · 右键菜单</th><th>月夜 · 右键菜单</th></tr>
<tr><td><img src="docs/media/day.png" width="302" alt="浅色菜单"></td><td><img src="docs/media/night.png" width="302" alt="深色菜单"></td></tr>
<tr><th>头顶多任务栏</th><th>用量详情</th></tr>
<tr><td valign="top"><img src="docs/media/tasks.png" width="275" alt="三个任务的会话名和状态"><br><br>左键点开可看每个任务的用时与 Token。任务减少后恢复紧凑栏。<br><br>所有示例使用模拟数据。</td><td><img src="docs/media/usage.png" width="302" alt="多任务用量、周额度及缓存命中率"></td></tr>
</table>

## 数据从哪里来

- 桌宠可独立运行。默认在本机读取近期会话文件的尾部和新增事件，最多同时跟踪四份记录。可在 **Codex 联动** 关闭。不会主动向 OpenAI 查询额度或调用模型。
- **隐私模式**保留已开启的任务状态，暂停匹配会话名，隐藏菜单、头顶栏、详情卡及托盘里的用量。用量继续在本地统计，可在 **Codex 联动** 里单独关闭读取。
- 用时包含等待确认的时间。没有明确的开始记录时，单任务省略计时，多任务用「—」表示。
- 默认允许显示会话名。多个活跃任务同时出现时，在启用相关开关的情况下，从本地 `session_index.jsonl` 最后 128 KiB 匹配标题。标题可能保留旧名称，也可能包含个人信息。缺失或被过滤时改用编号。
- 最多展开四行，其余显示数量。判断任务依赖事件，可能延迟、遗漏或无法区分具体阶段。任务结束不表示测试通过。审批仍在 Codex 中操作。
- 周额度与 5 小时额度仅展示有效的本机快照。周 Token 从本地周一零点累计可核实的增量，记录缺失或重启会造成低估。近 60 秒输出速率包含推理和等待时间。缓存展示命中百分比。缺少依据时显示「—」。
- 运行桌宠本身不安装 Hook。可选的 `pet-hook.exe` 只向本机命名管道发送最小状态信息。正式安装需用户预览并确认，信任由 Codex 管理。请勿公开个人配置、会话文件、备份或 `data/`。

## 从源码构建

使用 Windows x64、PowerShell 7 和 Rust stable 的 x64 工具链，包含 rustfmt 与 Clippy。本版在 Windows GNU 工具链 Rust 1.100.1 上验证。首次构建需要能访问 crates.io，已有完整缓存可以加 `-Offline`。

```powershell
git clone https://github.com/chuyi-qqq/xiaolong-codex-pet.git
Set-Location xiaolong-codex-pet
pwsh -NoProfile -File .\构建.ps1
```

脚本依次执行格式、编译、Clippy、单元测试及 Release 构建。默认输出到 `target/release/`，也可指定 `CARGO_TARGET_DIR`。可选参数 `-Toolchain` 指向包含 `bin` 的 Rust 工具链目录。开发时的临时配置放在 `_drafts/`。完整分发请保留四个 EXE、中英文使用说明、两份许可、署名及第三方声明。

| 代码 | 职责 |
| --- | --- |
| `src/art/` | 原画分层、眼神、敲键、振翅和互动动作 |
| `src/ui.rs`、`src/panel.rs`、`src/menu.rs` | 原生窗口、点击穿透、用量卡与菜单 |
| `src/bridge/` | 任务归属、额度、用量和本地事件 |
| `src/launch.rs`、`src/setup/` | 启动监听、自选安装和回滚 |

## 贡献与许可

提交问题时，请附 Windows 版本、显示缩放、软件版本和复现步骤。遮挡截图上的会话名与个人信息，无需上传会话日志或登录文件。

代码按 [MIT](LICENSE) 提供，角色图与演示素材按 [CC BY 4.0](ARTWORK.md) 提供。[第三方许可](THIRD-PARTY-NOTICES.txt)。本项目由社区独立维护，与 OpenAI 没有隶属关系。

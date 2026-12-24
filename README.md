<div align="center">

# XiaoLong · 小珑

**English**　·　[简体中文](README.zh-CN.md)

**A tiny dragon for your Windows desktop**

<img src="docs/media/xiaolong.gif" width="300" alt="XiaoLong tilts her ears, taps the heart on her tail twice and rubs her cheek">

Windows x64　·　Rust　·　English / 简体中文　·　No extra sign-in

[Download for Windows](https://github.com/chuyi-qqq/xiaolong-codex-pet/releases/latest)　·　[User guide](GUIDE.en.txt)　·　[Build from source](#build-from-source)

</div>

XiaoLong follows bubbles, draws a heart in the stars and naps while you work. When Codex gets busy, she pulls out a keyboard. A badge above her head shows active tasks and puts requests for approval first.

## Get started

Download the **windows-x64.zip** asset from [Releases](https://github.com/chuyi-qqq/xiaolong-codex-pet/releases/latest), extract the entire folder somewhere writable and run **xiaolong.exe**. Keep all four executables together. The package is unsigned. GitHub's **Code → Download ZIP** contains the source.

Right-click XiaoLong and pick **System**, **简体中文** or **English** at the bottom. System uses Simplified Chinese for Chinese Windows display languages and English elsewhere. Your choice takes effect immediately and stays on this PC. Session titles keep their original text.

<table>
<tr><th>Day</th><th>Night</th></tr>
<tr><td><img src="docs/media/day-en.png" width="302" alt="XiaoLong's light menu with the English option selected"></td><td><img src="docs/media/night-en.png" width="302" alt="XiaoLong's dark menu"></td></tr>
<tr><th>Task badge</th><th>Usage details</th></tr>
<tr><td valign="top"><img src="docs/media/tasks-en.png" width="275" alt="Three sample sessions with separate statuses"><br><br>Click the badge to see elapsed time and token counts by task. The list collapses when only one task remains.<br><br>All screenshots use simulated data.</td><td><img src="docs/media/usage-en.png" width="302" alt="Weekly quota, per-task tokens, cache hit rate and average output"></td></tr>
</table>

| To | Try |
| --- | --- |
| Play with her tail | While the built-in pet is resting, hover over the pink heart on her tail for about half a second. Move away before trying again |
| Pick a gesture | Right-click → Activities → Listen, Face rub or Tail tap. Sometimes she links two actions, like stretching after a nap |
| Wave hello | While she is idle, sweep the pointer above her horns three times, alternating directions. Keep idle animations on and click-through off. Wait 12 seconds between greetings |
| Navigate the menu | Right-click to open. Use arrow keys to move through the grid, Enter or Space to select, Backspace to go back and Esc to close |
| Check usage | Click the badge, the lower half of the pet or the tray icon. Pin the card to keep it open |
| Play | Tap her head or cheek, drag and release, or choose **Activities** |
| Change the theme | **Appearance → Night mode** |
| Share your screen | Right-click → **Privacy** to hide names, quota and token counts. Click again to restore your previous choices |
| Launch with Codex | **Codex → Launch with Codex** adds a per-user watcher after confirmation |
| Open both once | Run **start-together.exe** with the Microsoft Store version of Codex |
| Choose install and data folders | Run **pet-setup.exe**. Windows registration and hooks are optional |
| Bring her back | Leave full screen or click the tray icon. Right-click the tray icon to unlock click-through |

## What the numbers mean

- XiaoLong runs on its own. By default it reads the tails and new events of up to four recent local Codex session files. Turn this off under **Codex**. The pet makes no model calls or online quota requests.
- Privacy mode keeps the task status visible if enabled. It stops title lookup and hides usage on the menu, badge, detail card and tray. Local usage tracking continues unless you turn it off under **Codex**.
- Elapsed time includes waiting for approval. A missing start event leaves the clock blank or marked **—**.
- When multiple tasks are active, XiaoLong can match titles from the last 128 KiB of local `session_index.jsonl`. Names are on by default and may contain private information. Missing or filtered titles fall back to task numbers. The badge lists up to four tasks and counts the rest.
- Events may be incomplete or delayed. A finished turn does not guarantee passing tests. Review approval requests in Codex.
- The card shows only quota windows reported by a valid local snapshot. Weekly tokens count observed changes since Monday at local midnight. Restarts and missing records can lower totals. Output speed averages the last 60 seconds, including reasoning and wait time. Cache hits are percentages. **—** means unknown.
- Launching the pet leaves hooks alone. Optional local hook forwarding requires preview and confirmation in setup, followed by manual trust in Codex. Keep settings, backups, session files and the `data/` directory private.

## Build from source

Use Windows x64, PowerShell 7 and stable x64 Rust with rustfmt and Clippy. Tested with Rust 1.100.1 for Windows GNU. The first build needs crates.io. Use `-Offline` with a populated cache.

```powershell
git clone https://github.com/chuyi-qqq/xiaolong-codex-pet.git
Set-Location xiaolong-codex-pet
pwsh -NoProfile -File .\构建.ps1
```

The script checks formatting, compilation, Clippy and tests before building release binaries in `target/release/` or `CARGO_TARGET_DIR`. Pass `-Toolchain` to select a Rust directory containing `bin`. Temporary settings stay under `_drafts/`. Distribute the four EXEs with both user guides, licenses, artwork credits and third-party notices.

| Source | Purpose |
| --- | --- |
| `src/art/` | Layered artwork, eye movement, typing, wings and gestures |
| `src/ui.rs`, `src/panel.rs`, `src/menu.rs` | Native windows, hit testing, usage cards and controls |
| `src/language.rs`, `src/captions.rs` | Language selection and status labels |
| `src/bridge/` | Task attribution, quota snapshots and local events |
| `src/launch.rs`, `src/setup/` | Launch watcher, setup and rollback |

## Contributing and licensing

When reporting an issue, include the Windows version, display scale, app version, language and steps to reproduce it. Redact session names and personal details from screenshots. Leave out credentials and session logs.

[MIT code](LICENSE) · [CC BY 4.0 artwork and demos](ARTWORK.md) · [Third-party notices](THIRD-PARTY-NOTICES.txt). Independent community project, unaffiliated with OpenAI.

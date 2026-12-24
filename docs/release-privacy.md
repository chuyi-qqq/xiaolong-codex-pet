# 小珑发布前隐私检查 / Release privacy checks

## 中文

检查器只用 Python 3.11+ 标准库和 Git。每个完整克隆单独启用一次。请先审阅脚本，并核对下方基准提交中的角色原画、动图、参考图和许可证。不要用未经检查的分支作基准。

```powershell
python -I -B -X utf8 tools/privacy.py install 40a05e50197c2a3512b8a5402f9310edc290b33c
git pet-check
python -B tools/test_privacy.py
```

如果已有经过独立核验的同版发布包，首次安装时可加 `--reviewed-zip <文件>`。安装会拒绝覆盖已有钩子或同名别名。运行副本和审核记录位于本机 Git 元数据目录的 `xiaolong-privacy/` 下。切换分支不会替换运行副本。修改脚本后须先重新审阅并单独更新该副本。

- **推送**。普通 `git push` 自动核对待推送引用可达的完整历史，包括中间提交、作者邮箱、提交说明、标签、文件名与文件内容。使用 GitHub 的 noreply 提交邮箱。遇到风险、读取失败或未审核图片时拒绝推送。检查器仅报告类别、对象编号和必要的行号。可用 `git ls-tree -r <提交编号>` 在本机定位文件。
- **图片**。每个文件的路径和 SHA-256 都须与本地审核记录一致。新图先在隔离环境用虚构数据渲染，检查全部画面、动图各帧、背景和元数据。确认后用 `Get-FileHash -Algorithm SHA256` 计算摘要，仅向本地 `rules.json` 的 `media` 对应路径数组追加小写摘要。保留原有记录。不要把审核记录或个人关键词提交进仓库。
- **打包**。先提交待发布内容，再从干净的工作区构建。在仓库根目录运行以下命令。示例用 PowerShell，从 Cargo.toml 取版本号。目标文件必须不存在。若使用自定义构建目录，请相应调整二进制目录。

```powershell
$v = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
$zip = "../xiaolong-codex-pet-v$v-windows-x64.zip"
git pet-package target/release $zip
git pet-check --zip $zip
```

只收录四个程序、提交中的六份说明与许可和校验清单。程序会检查包内成员、路径、大小、校验值、文档一致性和 EXE 中的敏感字符串。只有检查通过才写出 ZIP。推送时还会自动检查仓库根目录、其上级目录和 `dist/` 中与当前版本同名的发布包。推送版本标签必须有对应的已核验 ZIP。

- **上传附件**。如已配置 GitHub CLI，在发布标签对应的提交上可用 `git pet-upload $zip` 向已存在的 Release 上传。它先重新检查标签、源码、图片及 ZIP，且不覆盖同名附件。只有这条命令会主动发起附件上传。网页手工上传前，先对要选择的原文件运行 `git pet-check --zip $zip`，确认通过后再上传。
- **范围**。这是本地检查，无法拦截网页拖放、其他客户端、跳过钩子的操作或未启用检查器的克隆。它不识别任意图片语义，不能保证识别所有个人信息。发布说明和最终附件仍需人工复核。无需改动任何 Codex 配置。

## English

Use a full Git clone and Python 3.11 or newer. Review the script and all media in the baseline history before running the installation commands above. Never enroll an unreviewed branch. The optional `--reviewed-zip` argument enrolls a separately verified package for the same version. Existing hooks and conflicting aliases are left alone.

1. **Push** using regular Git. The local pre-push hook checks the full reachable history of the proposed refs, including intermediate revisions, identities, messages, paths and content. Use GitHub noreply email addresses. Checks fail closed. Use the reported commit and blob IDs with `git ls-tree -r` to locate a finding privately.
2. **Review media** at full size, including all animation frames and metadata. Use fictional data. Only after review, append the lowercase SHA-256 to the matching path in the local `media` map. The trusted scanner and `rules.json` live under `xiaolong-privacy/` in the Git common directory. Never publish this directory. Review updates to the installed copy separately from changes to the tracked source.
3. **Package** a clean committed build using the PowerShell example above. The destination must be new. The tool checks the four Windows binaries, six documents from Git, checksums and ZIP structure before writing. Pushes recheck matching versioned archives in the repository root, its parent and `dist/`. Version tags require a verified package.
4. **Upload** with `git pet-upload $zip` from the tagged commit to an existing GitHub release if GitHub CLI is available. It verifies the source and archive again and never replaces an asset. For a manual web upload, first run `git pet-check --zip $zip` against the exact file.

Local Git hooks cannot intercept browser uploads, other clients, bypassed hooks or unconfigured clones. Pattern matching and reviewed image digests cannot detect all personal information. Review the final files and release notes before publication. No Codex settings are changed.

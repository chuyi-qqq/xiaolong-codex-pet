use super::*;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{json, Value};
use std::collections::HashSet;
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, ReplaceFileW, MOVEFILE_WRITE_THROUGH};

pub const EVENTS: [&str; 7] = [
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PermissionRequest",
    "Stop",
    "Interrupt",
    "PostModelRequest",
];

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct HookRecord {
    pub path: PathBuf,
    pub cmd_shell: bool,
    pub stamp: u64,
    original: Option<String>,
    merged: String,
}
impl HookRecord {
    pub fn original_backup(&self) -> Option<(PathBuf, String)> {
        self.original
            .as_ref()
            .map(|sha| (backup_path(&self.path, self.stamp), sha.clone()))
    }
}

pub struct Change {
    pub path: PathBuf,
    pub backup: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

pub fn command(dir: &Path, cmd_shell: bool) -> Result<String> {
    let exe = dir.join("pet-hook.exe");
    let s = exe.to_str().ok_or(tr(
        "Hook 路径需要有效的 Unicode 字符。",
        "The hook path must be valid Unicode.",
    ))?;
    if !s
        .chars()
        .all(|c| c.is_alphanumeric() || "\\:.-_ ()".contains(c))
    {
        return Err(
            tr("启用 Hook 时请使用中英文、数字、空格、下划线、点、括号或短横线组成的安装路径。", "For hooks, use a path with English or Chinese letters, digits, spaces, underscores, periods, parentheses or hyphens.").into(),
        );
    }
    Ok(if !s.contains([' ', '(', ')']) {
        s.to_owned()
    } else if cmd_shell {
        format!("\"{s}\"")
    } else {
        format!("& '{s}'")
    })
}

fn handler(cmd: &str) -> Value {
    json!({"hooks":[{"type":"command","command":cmd,"async":true,"timeout":1}]})
}

// serde_json::Value normally keeps only the final occurrence of a key.
// Reject ambiguous input before converting it to an editable tree.
#[derive(Copy, Clone)]
struct Unique;
impl<'de> DeserializeSeed<'de> for Unique {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> std::result::Result<(), D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Unique {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> std::result::Result<(), M::Error> {
        let mut keys = HashSet::new();
        while let Some(k) = map.next_key::<String>()? {
            if !keys.insert(k) {
                return Err(de::Error::custom("duplicate field"));
            }
            map.next_value_seed(self)?;
        }
        Ok(())
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> std::result::Result<(), S::Error> {
        while seq.next_element_seed(self)?.is_some() {}
        Ok(())
    }
    fn visit_bool<E>(self, _: bool) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> std::result::Result<(), E> {
        Err(E::custom("non-integer"))
    }
    fn visit_str<E>(self, _: &str) -> std::result::Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> std::result::Result<(), E> {
        Ok(())
    }
}

fn parse(raw: &[u8]) -> Result<Value> {
    Unique
        .deserialize(&mut serde_json::Deserializer::from_slice(raw))
        .map_err(|_| {
            tr(
                "hooks.json 有重复键、非整数或无效 JSON。为保护原件已中止。",
                "Duplicate keys, non-integers or invalid JSON in hooks.json. Original kept.",
            )
        })?;
    let v: Value = serde_json::from_slice(raw)
        .map_err(|_| tr("hooks.json 格式无效。", "Invalid hooks.json."))?;
    if !v.is_object() || v.get("hooks").is_some_and(|h| !h.is_object()) {
        return Err(tr(
            "hooks.json 结构有误，未作改动。",
            "Invalid hooks.json structure. No changes made.",
        )
        .into());
    }
    if let Some(events) = v.get("hooks").and_then(Value::as_object) {
        for groups in events.values() {
            for group in groups
                .as_array()
                .ok_or(tr("Hook 事件应是数组。", "Hook events must be arrays."))?
            {
                let handlers = group.get("hooks").and_then(Value::as_array).ok_or(tr(
                    "处理器组结构错误，未作改动。",
                    "Invalid handler group. No changes made.",
                ))?;
                if handlers.iter().any(|h| {
                    !h["type"].is_string() || (h["type"] == "command" && !h["command"].is_string())
                }) {
                    return Err(tr(
                        "处理器格式错误，未作改动。",
                        "Invalid handler. No changes made.",
                    )
                    .into());
                }
            }
        }
    }
    Ok(v)
}

fn encode(v: &Value) -> Result<Vec<u8>> {
    let mut b = serde_json::to_vec_pretty(v)?;
    b.push(b'\n');
    if b.len() as u64 > MAX_JSON {
        return Err(tr(
            "更新后的配置超出安全大小，已停止。",
            "Updated settings exceed the safe size limit.",
        )
        .into());
    }
    Ok(b)
}

fn add(original: Option<&[u8]>, cmd: &str) -> Result<Vec<u8>> {
    let mut doc = original
        .map(parse)
        .transpose()?
        .unwrap_or_else(|| json!({}));
    if doc.get("hooks").is_none() {
        doc["hooks"] = json!({});
    }
    let entry = handler(cmd);
    for event in EVENTS {
        let list = doc["hooks"]
            .as_object_mut()
            .ok_or(tr("缺少 hooks 对象。", "Missing hooks object."))?
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or(tr(
                "事件列表格式错误，已中止。",
                "Invalid event list. Operation stopped.",
            ))?;
        if list.iter().any(|group| {
            group
                .get("hooks")
                .and_then(Value::as_array)
                .is_some_and(|items| {
                    items
                        .iter()
                        .any(|i| i["command"] == cmd || i["commandWindows"] == cmd)
                })
        }) {
            return Err(tr(
                "已有相同的桌宠 Hook，请先检查原配置，避免重复接收。",
                "A matching hook exists. Check your settings to avoid duplicate events.",
            )
            .into());
        }
        list.push(entry.clone());
    }
    encode(&doc)
}

fn subtract(current: &[u8], original: Option<&[u8]>, cmd: &str) -> Result<Vec<u8>> {
    let mut doc = parse(current)?;
    let prior = original
        .map(parse)
        .transpose()?
        .unwrap_or_else(|| json!({}));
    let entry = handler(cmd);
    let mut changed = false;
    if let Some(map) = doc.get_mut("hooks").and_then(Value::as_object_mut) {
        for event in EVENTS {
            let Some(groups) = map.get_mut(event) else {
                continue;
            };
            let list = groups.as_array_mut().ok_or(tr(
                "事件列表发生冲突，已停止卸载。",
                "Event list conflict. Uninstall stopped.",
            ))?;
            if let Some(index) = list.iter().position(|x| x == &entry) {
                list.remove(index);
                changed = true;
                if list.is_empty() && prior["hooks"].get(event).is_none() {
                    map.remove(event);
                }
            }
        }
        if changed && map.is_empty() && prior.get("hooks").is_none() {
            doc.as_object_mut()
                .ok_or(tr("配置结构异常。", "Invalid settings structure."))?
                .remove("hooks");
        }
    }
    let residue = serde_json::to_string(&doc["hooks"])?.to_ascii_lowercase();
    let path = cmd.trim_start_matches("& ").trim_matches(['\'', '"']);
    let escaped = serde_json::to_string(path)?
        .trim_matches('"')
        .to_ascii_lowercase();
    if residue.contains(&escaped) || residue.contains(&escaped.replace("\\\\", "/")) {
        return Err(
            tr("发现用户修改或复制过的桌宠 Hook。为保留修改已停止卸载，请先核对本工具的条目。", "XiaoLong hooks have been edited or duplicated. Uninstall stopped. Check your changes first.").into(),
        );
    }
    if changed {
        encode(&doc)
    } else {
        Ok(current.to_vec())
    }
}

fn backup_path(path: &Path, stamp: u64) -> PathBuf {
    path.with_file_name(format!("hooks.xiaolong-{stamp}.bak"))
}

pub fn plan_install(path: &Path, dir: &Path, cmd_shell: bool) -> Result<(HookRecord, Change)> {
    let before = read_optional(path)?;
    let after = add(before.as_deref(), &command(dir, cmd_shell)?)?;
    let stamp = nonce();
    let meta = HookRecord {
        path: path.into(),
        cmd_shell,
        stamp,
        original: before.as_deref().map(digest),
        merged: digest(&after),
    };
    Ok((
        meta,
        Change {
            path: path.into(),
            backup: backup_path(path, stamp),
            before,
            after: Some(after),
        },
    ))
}

pub fn plan_uninstall(path: &Path, dir: &Path, rec: &HookRecord) -> Result<Option<Change>> {
    if path != rec.path || path.file_name() != Some("hooks.json".as_ref()) {
        return Err(tr(
            "当前 Codex 配置路径与安装时不一致，请使用原来账户和配置目录。",
            "Codex settings path changed. Use the original account and folder.",
        )
        .into());
    }
    let Some(current) = read_optional(path)? else {
        return Ok(None);
    };
    if rec.original.as_ref() == Some(&digest(&current)) {
        return Ok(None);
    }
    let before = if let Some(hash) = &rec.original {
        let original = read_optional(&backup_path(path, rec.stamp))?.ok_or(tr(
            "安装前备份缺失。请先找回原件。",
            "Pre-install backup missing. Recover the original before continuing.",
        ))?;
        if digest(&original) != *hash {
            return Err(tr(
                "安装前备份已改变，已中止。",
                "Pre-install backup changed. Operation stopped.",
            )
            .into());
        }
        Some(original)
    } else {
        None
    };
    let cmd = command(dir, rec.cmd_shell)?;
    if digest(&add(before.as_deref(), &cmd)?) != rec.merged {
        return Err(tr(
            "安装清单与备份不符，已停止卸载。",
            "Manifest and backup do not match. Uninstall stopped.",
        )
        .into());
    }
    let after = if digest(&current) == rec.merged {
        before
    } else {
        let edited = subtract(&current, before.as_deref(), &cmd)?;
        if edited == current {
            return Ok(None);
        }
        Some(edited)
    };
    Ok(Some(Change {
        path: path.into(),
        backup: backup_path(path, nonce()),
        before: Some(current),
        after,
    }))
}

impl Change {
    pub fn apply(&self, mode: &Mode) -> Result<()> {
        mode.check(&self.path)?;
        mode.check(&self.backup)?;
        if self.path.file_name() != Some("hooks.json".as_ref()) {
            return Err(tr("配置目标错误。", "Incorrect settings destination.").into());
        }
        if read_optional(&self.path)? != self.before {
            return Err(tr(
                "预览后配置发生变化，请重新预览。",
                "Settings changed. Review the preview again.",
            )
            .into());
        }
        let Some(next) = &self.after else {
            return mode.recycle(&self.path);
        };
        if self.backup.try_exists()? {
            return Err(tr(
                "备份位置已占用，原件未改动。",
                "Backup path in use. Original kept.",
            )
            .into());
        }
        let temp = self
            .path
            .with_file_name(format!("hooks.xiaolong-{}.new", nonce()));
        write_new(&temp, next)?;
        if self.before.is_none() {
            return move_new(&temp, &self.path);
        }
        if self.backup.try_exists()? || read_optional(&self.path)? != self.before {
            return Err(tr(
                "备份位置冲突或源文件已变化。已保留临时文件。",
                "Backup conflict or source file changed. Temporary file kept.",
            )
            .into());
        }
        // ReplaceFileW saves the replaced file before installing its replacement,
        // and inherits the original security descriptor on the same volume.
        let ok = unsafe {
            ReplaceFileW(
                wide(&self.path).as_ptr(),
                wide(&temp).as_ptr(),
                wide(&self.backup).as_ptr(),
                0,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(1177)
                && !self.path.try_exists()?
                && read_optional(&self.backup)? == self.before
            {
                move_new(&self.backup, &self.path)?;
            }
            return Err(err.into());
        }
        if read_optional(&self.backup)? != self.before
            || read_optional(&self.path)?.as_ref() != Some(next)
        {
            return Err(tr("配置并发修改，已保留备份。请检查配置与相邻备份后再继续。", "Concurrent edit detected. Check settings and the adjacent backup before continuing.").into());
        }
        Ok(())
    }
}

fn move_new(from: &Path, to: &Path) -> Result<()> {
    let success = unsafe {
        MoveFileExW(
            wide(from).as_ptr(),
            wide(to).as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    };
    if success == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_ambiguous_json_and_bad_handler_shape() {
        for raw in [
            r#"{"hooks":{},"hooks":{}}"#,
            r#"{"hooks":{"Stop":true}}"#,
            r#"{"hooks":{"Stop":[{}]}}"#,
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command"}]}]}}"#,
            r#"{"hooks":{"Stop":[{"x":0,"x":1}]}}"#,
            "[]",
            "{",
            r#"{"value":1e30}"#,
        ] {
            assert!(add(Some(raw.as_bytes()), "pet-hook.exe").is_err());
        }
    }
    #[test]
    fn preserves_user_edits_and_rejects_modified_owned_entry() {
        let orig = br#"{"hooks":{"Stop":[]},"description":"hello"}"#;
        let cmd = r"E:\pet\pet-hook.exe";
        let added = add(Some(orig), cmd).unwrap();
        assert!(add(Some(&added), cmd).is_err());
        let mut doc = parse(&added).unwrap();
        for event in EVENTS {
            assert_eq!(doc["hooks"][event][0], handler(cmd));
        }
        doc["description"] = json!("new");
        let edited = subtract(&encode(&doc).unwrap(), Some(orig), cmd).unwrap();
        assert_eq!(
            parse(&edited).unwrap(),
            json!({"description":"new","hooks":{"Stop":[]}})
        );
        doc["hooks"]["Stop"][0]["hooks"][0]["timeout"] = json!(2);
        assert!(subtract(&encode(&doc).unwrap(), Some(orig), cmd).is_err());
    }
    #[test]
    fn windows_command_forms_are_bounded() {
        assert_eq!(
            command(Path::new(r"E:\小珑"), false).unwrap(),
            r"E:\小珑\pet-hook.exe"
        );
        assert_eq!(
            command(Path::new(r"E:\a b"), false).unwrap(),
            r"& 'E:\a b\pet-hook.exe'"
        );
        assert_eq!(
            command(Path::new(r"E:\a b"), true).unwrap(),
            r#""E:\a b\pet-hook.exe""#
        );
        for dir in [r"E:\a'b", r"E:\a%cmd%", r"E:\a&foo", r"E:\a!foo"] {
            assert!(command(Path::new(dir), false).is_err());
        }
    }
}

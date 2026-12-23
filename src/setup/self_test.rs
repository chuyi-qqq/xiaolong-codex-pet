use super::*;
use serde_json::json;

fn allowed(root: &Path) -> bool {
    matches!(root.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(b'E'|b'e')))
        && !root
            .components()
            .any(|p| p.as_os_str().eq_ignore_ascii_case(".codex"))
        && root.is_absolute()
}
pub fn run(root: &Path) -> Result<()> {
    if !allowed(root) {
        return Err("自测仅允许 E 盘全新目录。".into());
    }
    guard(root)?;
    fs::create_dir(root)?;
    let result = exercise(root);
    let report = match &result {
        Ok(source) => json!({"ok":true,"events":hookfile::EVENTS,"source":source,
            "tests":["new install","restore byte-for-byte","backup","user edits","empty config",
                "race rejection","changed executable protection","sandbox recycle","no-overwrite",
                "rollback on backup failure","portable install without hooks","sandbox path rejection",
                "optional verified backup recycling","dual-launcher install and removal"],
            "executables":BINARIES,
            "live_configuration":false,"registry":false,"recycle":"sandbox"}),
        Err(e) => json!({"ok":false,"error":e.to_string()}),
    };
    write_new(
        &root.join("self-test.json"),
        &serde_json::to_vec_pretty(&report)?,
    )?;
    result.map(|_| ())
}
fn exercise(root: &Path) -> Result<&'static str> {
    let mode = Mode::Sandbox(root.into());
    let home = root.join("mock-codex-home");
    fs::create_dir(root.join("mock-recycle"))?;
    fs::create_dir(&home)?;
    let mut source = setup_dir()?;
    let real = BINARIES.iter().all(|name| source.join(name).is_file());
    if !real {
        if !cfg!(debug_assertions) {
            return Err("发布包缺少可执行文件，请核对桌宠、双启动入口、Hook 和安装器。".into());
        }
        source = root.join("mock-package");
        fs::create_dir(&source)?;
        for name in BINARIES {
            write_new(&source.join(name), name.as_bytes())?;
        }
    }
    let original=b"{\r\n  \"description\": \"existing\", \"hooks\": {\"Stop\": [ {\"hooks\":[{\"type\":\"command\",\"command\":\"existing.exe\"}]} ]}\r\n}\r\n";
    let path = home.join("hooks.json");
    if mode.check(&root.join("..").join("outside")).is_ok()
        || mode.check(root.parent().ok_or("缺少上级目录")?).is_ok()
    {
        return Err("未阻止沙盒越界。".into());
    }
    write_new(&path, original)?;
    let failed = root.join("故障恢复");
    let hooks = hookfile::plan_install(&path, &failed, false)?;
    let clash = hooks.1.backup.clone();
    write_new(&clash, b"must not overwrite")?;
    let attempt = Install {
        dir: failed.clone(),
        data: failed.join("data"),
        register: false,
        hooks: Some(hooks),
    };
    if attempt.perform(&source, &mode).is_ok()
        || failed.try_exists()?
        || fs::read(&clash)? != b"must not overwrite"
        || fs::read(&path)? != original
    {
        return Err("备份冲突时未完整回滚。".into());
    }
    let plain = root.join("独立运行");
    Install {
        dir: plain.clone(),
        data: plain.join("data"),
        register: false,
        hooks: None,
    }
    .perform(&source, &mode)?;
    Removal::plan(&plain, &mode)?.perform(&mode, false)?;
    if plain.try_exists()? || fs::read(&path)? != original {
        return Err("独立安装未完全恢复。".into());
    }
    for scenario in 0..3 {
        let dir = root.join(format!("测试 安装-{scenario}"));
        let data = if scenario == 1 {
            root.join("自选 存档")
        } else {
            dir.join("data")
        };
        if scenario == 2 {
            mode.recycle(&path)?;
        }
        let hooks = hookfile::plan_install(&path, &dir, scenario == 1)?;
        let backup = hooks.1.backup.clone();
        let stale = hookfile::plan_install(&path, &dir, scenario == 1)?.1;
        let install = Install {
            dir: dir.clone(),
            data: data.clone(),
            register: false,
            hooks: Some(hooks),
        };
        install.perform(&source, &mode)?;
        let launcher = "start-together.exe";
        if file_digest(&dir.join(launcher))? != file_digest(&source.join(launcher))? {
            return Err("双启动入口校验失败。".into());
        }
        if scenario != 2 && fs::read(&backup)? != original {
            return Err("备份与原件不同。".into());
        }
        if stale.apply(&mode).is_ok() {
            return Err("未阻止过期预览写入。".into());
        }
        if write_new(&dir.join("xiaolong.exe"), b"changed").is_ok() {
            return Err("未阻止覆盖。".into());
        }
        let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        for event in hookfile::EVENTS {
            let handler = doc["hooks"][event]
                .as_array()
                .and_then(|a| a.last())
                .ok_or("缺失事件")?;
            if handler["hooks"][0]["async"] != true {
                return Err("错误的异步选项。".into());
            }
        }
        if scenario == 1 {
            if fs::read_to_string(dir.join(DATA_PATH))? != data.to_string_lossy() {
                return Err("数据目录错误。".into());
            }
            write_new(&data.join("keep.txt"), b"keep")?;
            write_new(&dir.join("user-note.txt"), b"keep")?;
            doc["hooks"]["Stop"]
                .as_array_mut()
                .ok_or("缺少 Stop")?
                .push(json!({"hooks":[{"type":"command","command":"user-addition.exe"}]}));
            mode.recycle(&path)?;
            write_new(&path, &serde_json::to_vec(&doc)?)?;
            let app = dir.join("xiaolong.exe");
            let saved = dir.join("copy.saved");
            fs::rename(&app, &saved)?;
            write_new(&app, b"replaced")?;
            if Removal::plan(&dir, &mode).is_ok() {
                return Err("未保护用户修改过的文件。".into());
            }
            mode.recycle(&app)?;
            fs::rename(saved, &app)?;
        }
        let removal = Removal::plan(&dir, &mode)?;
        let expected = removal.backups.clone();
        removal.perform(&mode, scenario == 0)?;
        if scenario != 2
            && (expected.len() != 2
                || expected
                    .iter()
                    .any(|(file, _)| file.exists() != (scenario == 1)))
        {
            return Err("配置备份回收范围不符合预览。".into());
        }
        if dir.join(MANIFEST).exists() || BINARIES.iter().any(|n| dir.join(n).exists()) {
            return Err("残留安装文件。".into());
        }
        match scenario {
            0 if fs::read(&path)? != original => return Err("未按字节原样还原。".into()),
            1 => {
                let doc: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
                if doc["hooks"]["Stop"].as_array().map(Vec::len) != Some(2)
                    || doc["hooks"]["Stop"][0]["hooks"][0]["command"] != "existing.exe"
                    || doc["hooks"]["Stop"][1]["hooks"][0]["command"] != "user-addition.exe"
                    || fs::read(data.join("keep.txt"))? != b"keep"
                    || fs::read(dir.join("user-note.txt"))? != b"keep"
                {
                    return Err("用户配置或数据未保留。".into());
                }
            }
            2 if path.try_exists()? => return Err("卸载后仍有新建的配置文件。".into()),
            _ => (),
        }
    }
    Ok(if real {
        "adjacent package"
    } else {
        "fixture package"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolation() {
        for name in [
            r"C:\users\demo\.codex",
            r"\\machine\test",
            r"E:\.codex\test",
            r"relative",
            r"E:\new\..\test",
        ] {
            let root = Path::new(name);
            assert!(!allowed(root) || guard(root).is_err());
        }
    }
}

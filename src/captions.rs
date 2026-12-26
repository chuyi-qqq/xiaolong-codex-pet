//! Only local state labels are translated. User-supplied task names bypass this table.
use crate::language::english;

pub fn status(value: &str) -> &str {
    if !english() {
        return value;
    }
    match value {
        "暂无任务" => "Idle",
        "任务已完成" => "Task complete",
        "本轮已结束" => "Turn ended",
        "已中断" => "Interrupted",
        "任务失败" => "Task failed",
        "请求异常" => "Request error",
        "状态待确认" => "Status unknown",
        "等待确认" => "Needs approval",
        "协作处理中" => "Assisting",
        "多任务进行中" => "Multiple tasks",
        "正在思考" => "Thinking",
        "任务进行中" => "Working",
        "等确认" => "Review",
        "思考中" => "Thinking",
        "进行中" => "Active",
        "运行中" => "Live",
        "侧栏空闲" => "Idle",
        "跟踪中" => "Tracking",
        "活跃" => "Active",
        "已完成" => "Done",
        "已结束" => "Ended",
        "已回复" => "Replied",
        "中断" => "Stopped",
        "失败" => "Failed",
        "异常" => "Error",
        "待核实" => "Unknown",
        _ => value,
    }
}

pub fn heading(value: &str) -> std::borrow::Cow<'_, str> {
    if english() {
        match value {
            "Codex 快照 · 刚刚" => return "Codex snapshot · just now".into(),
            "本地估算 · 暂无数据" => return "Local estimate · no data".into(),
            "本地估算 · 本次运行" => return "Local estimate · this run".into(),
            "本地估算 · 最近会话" => return "Local estimate · latest session".into(),
            _ => {}
        }
        if let Some(n) = value
            .strip_prefix("Codex 快照 · ")
            .and_then(|s| s.strip_suffix(" 分钟前"))
        {
            return format!("Codex snapshot · {n} min ago").into();
        }
    }
    value.into()
}

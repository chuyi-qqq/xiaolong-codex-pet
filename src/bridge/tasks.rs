use super::rollout;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TaskRow {
    pub name: String,
    pub elapsed_secs: Option<u64>,
    pub state: &'static str,
    pub tokens: Option<u64>,
}

#[derive(Default)]
pub(super) struct Titles {
    names: Vec<(u64, String)>,
    checked: Option<std::time::Instant>,
    keys: Vec<u64>,
}

impl Titles {
    // The index contains session titles only. Never infer a title from conversation text.
    pub(super) fn get(&mut self, sessions: Vec<u64>, refresh: bool) -> Vec<(u64, String)> {
        if sessions.is_empty() {
            *self = Self::default();
        } else if self.keys != sessions
            || self
                .checked
                .is_none_or(|t| t.elapsed().as_secs() >= if refresh { 2 } else { 15 })
        {
            self.keys = sessions;
            self.checked = Some(std::time::Instant::now());
            self.names = rollout::titles(&self.keys).unwrap_or_default();
        }
        self.names.clone()
    }
}

pub(super) fn safe_label(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count()>80 || name.chars().any(|c|c.is_control() || matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'/'|'\\'|'@'|'='|'<'|'>'|'|'|'\u{feff}')){
        return None
    }
    let lower = name.to_lowercase();
    if [
        "sk-",
        "ghp_",
        "github_pat_",
        "bearer",
        "secret",
        "token",
        "cookie",
        "password",
        "api_key",
        "apikey",
        "密码",
        "口令",
        "密钥",
        "私钥",
        "凭据",
        "验证码",
        "auth.",
        "://",
        "ssh-",
        "eyj",
    ]
    .iter()
    .any(|s| lower.contains(s))
        || name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|s| s.len() >= 20)
        || name.bytes().filter(u8::is_ascii_digit).count() > 8
    {
        return None;
    }
    let mut chars = name.chars();
    let mut label: String = chars.by_ref().take(26).collect();
    if chars.next().is_some() {
        label.push('…')
    }
    Some(label)
}

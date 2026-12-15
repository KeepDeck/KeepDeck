//! The lifecycle fields of OSC 7501 (soloterm.com/docs/terminal/program-status).
//! Free-form notification text and unknown extensions stay out of the facts.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramStatus {
    pub state: String,
    pub app: Option<String>,
    pub id: Option<String>,
    pub reason: Option<String>,
    pub progress: Option<u8>,
}

impl ProgramStatus {
    pub(crate) fn parse(data: &str) -> Option<Self> {
        // Even a full record with base64 title and message fits in 4 KiB.
        if data.len() > 4096 || data.chars().any(char::is_control) {
            return None;
        }
        let (mut state, mut app, mut id, mut reason, mut progress) = (None, None, None, None, None);
        for field in data.split(':') {
            let (key, value) = field.split_once('=')?;
            let slot = match key {
                "state" => &mut state,
                "app" => &mut app,
                "id" => &mut id,
                "kind" => &mut reason,
                "progress" => &mut progress,
                _ => continue,
            };
            if value.is_empty() || slot.replace(value).is_some() {
                return None;
            }
        }
        let state = state?;
        if !matches!(
            state,
            "idle" | "working" | "blocked" | "done" | "error" | "clear"
        ) || app.is_some_and(|s| s.len() > 32)
            || id.is_some_and(|s| !valid_id(s))
            || reason.is_some_and(|r| {
                state != "blocked" || !matches!(r, "permission" | "question" | "auth")
            })
        {
            return None;
        }
        let progress = match progress {
            None => None,
            Some(p)
                if matches!(state, "working" | "blocked")
                    && p.bytes().all(|c| c.is_ascii_digit()) =>
            {
                Some(p.parse::<u8>().ok().filter(|n| *n <= 100)?)
            }
            _ => return None,
        };
        Some(Self {
            state: state.into(),
            app: app.map(String::from),
            id: id.map(String::from),
            reason: reason.map(String::from),
            progress,
        })
    }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.split('/').enumerate().all(|(index, part)| {
            index < 8
                && (1..=32).contains(&part.len())
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_.+-".contains(&c))
        })
}

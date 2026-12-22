//! The accounts as they stood last, `usage-cache.json`, in the form builds
//! up to 0.38.9 wrote and read it. It only spares the bar an empty start, so
//! what does not read is left out, entry by entry.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;

use keepdeck_fs::write_atomic;
use serde::Serialize;
use serde_json::Value;

use crate::domain::account::{Account, AccountWindow, Extra, Known, Part};
use crate::domain::port::{LastStore, StoreError};
use crate::domain::readings::last::Accounts;
use crate::domain::window::Period;

/// The accounts' file in KeepDeck's home.
pub const LAST_FILE: &str = "usage-cache.json";

const VERSION: u32 = 1;
const MINUTE_MS: f64 = 60_000.0;

#[derive(Serialize)]
struct FileOnDisk<'a> {
    version: u32,
    accounts: BTreeMap<&'a str, AccountOnDisk<'a>>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum AccountOnDisk<'a> {
    Reported {
        windows: Vec<WindowOnDisk<'a>>,
        reported_at: i64,
        source_pane_id: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        extra_usage: Option<ExtraOnDisk<'a>>,
        /// Null where its windows were never stated whole.
        stated_at: Option<i64>,
    },
    Unavailable { reason: &'static str, reported_at: i64, stated_at: Option<i64> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowOnDisk<'a> {
    used_pct: f64,
    resets_at: Option<i64>,
    window_minutes: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    starts_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meter: Option<&'a str>,
    /// Left out where it is as old as its account.
    #[serde(skip_serializing_if = "Option::is_none")]
    read_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_by: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    parts: Vec<PartOnDisk<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PartOnDisk<'a> {
    name: &'a str,
    used_pct: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtraOnDisk<'a> {
    currency: &'a str,
    used_this_month: f64,
    monthly_cap: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    balance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_at: Option<i64>,
}

fn encode(known: &Known) -> AccountOnDisk<'_> {
    let stated_at = known.stated_at;
    match &known.account {
        Account::Unavailable { at } => AccountOnDisk::Unavailable { reason: "api-key", reported_at: *at, stated_at },
        Account::Reported { windows, extra, at, pane } => {
            let own = |read_at: i64| (read_at < *at).then_some(read_at);
            let extra_usage = extra.as_ref().map(|extra| ExtraOnDisk {
                currency: &extra.currency,
                used_this_month: extra.used_this_month,
                monthly_cap: extra.monthly_cap,
                balance: extra.balance,
                read_at: own(extra.read_at),
            });
            AccountOnDisk::Reported {
                windows: windows.iter().map(|window| encode_window(window, own(window.read_at))).collect(),
                reported_at: *at,
                source_pane_id: pane.as_deref().unwrap_or(""),
                extra_usage,
                stated_at,
            }
        }
    }
}

fn encode_window(window: &AccountWindow, read_at: Option<i64>) -> WindowOnDisk<'_> {
    WindowOnDisk {
        used_pct: window.used_pct,
        resets_at: window.period.resets_at,
        window_minutes: window.period.length_ms.map(|length| length as f64 / MINUTE_MS),
        starts_at: window.period.starts_at,
        scope: window.scope.as_deref(),
        meter: window.meter.as_deref(),
        read_at,
        read_by: window.read_by,
        parts: window.parts.iter().map(|part| PartOnDisk { name: &part.name, used_pct: part.used_pct }).collect(),
    }
}

fn number(value: &Value, name: &str) -> Option<f64> {
    value.get(name).and_then(Value::as_f64).filter(|number| number.is_finite())
}

fn instant(value: &Value, name: &str) -> Option<i64> {
    number(value, name).map(|at| at as i64)
}

fn text(value: &Value, name: &str) -> Option<String> {
    value.get(name).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_string)
}

/// None for an account that does not read, and for one without windows by
/// its billing: there is nothing of it to show.
fn decode(value: &Value) -> Option<Known> {
    if value.get("kind").and_then(Value::as_str) != Some("reported") {
        return None;
    }
    let at = instant(value, "reportedAt")?;
    let listed = value.get("windows")?.as_array()?;
    let windows: Vec<AccountWindow> = listed.iter().filter_map(|window| decode_window(window, at)).collect();
    // No limits at all is a state like any other; a list that lost all it
    // had is damage.
    if windows.is_empty() && !listed.is_empty() {
        return None;
    }
    let whole = windows.len() == listed.len();
    let stated_at = match value.get("statedAt") {
        Some(Value::Null) => None,
        // Written before the time was kept: as whole as its newest report.
        stated => Some(stated.and_then(Value::as_f64).filter(|at| at.is_finite()).map_or(at, |stated| at.min(stated as i64))),
    };
    let extra = value.get("extraUsage").and_then(|extra| decode_extra(extra, at));
    Some(Known {
        account: Account::Reported { windows, extra, at, pane: None },
        stated_at: stated_at.filter(|_| whole),
    })
}

fn decode_window(value: &Value, at: i64) -> Option<AccountWindow> {
    let meter = match value.get("meter") {
        None => None,
        // A meter that does not read names no window that could be placed.
        Some(_) => Some(text(value, "meter").filter(|name| !name.contains('\0'))?),
    };
    let part = |part: &Value| Some(Part { name: text(part, "name")?, used_pct: number(part, "usedPct")?.clamp(0.0, 100.0) });
    Some(AccountWindow {
        meter,
        scope: text(value, "scope"),
        period: Period {
            length_ms: number(value, "windowMinutes").map(|minutes| (minutes * MINUTE_MS).round() as i64),
            starts_at: instant(value, "startsAt"),
            resets_at: instant(value, "resetsAt"),
        },
        used_pct: number(value, "usedPct")?.clamp(0.0, 100.0),
        parts: value.get("parts").and_then(Value::as_array).map(|parts| parts.iter().filter_map(part).collect()).unwrap_or_default(),
        read_at: instant(value, "readAt").unwrap_or(at),
        read_by: instant(value, "readBy"),
    })
}

fn decode_extra(value: &Value, at: i64) -> Option<Extra> {
    Some(Extra {
        currency: text(value, "currency")?,
        used_this_month: number(value, "usedThisMonth")?,
        monthly_cap: match value.get("monthlyCap")? {
            Value::Null => None,
            _ => Some(number(value, "monthlyCap")?),
        },
        balance: number(value, "balance"),
        read_at: instant(value, "readAt").unwrap_or(at),
    })
}

/// The accounts stored at `path`.
pub struct LastFile {
    path: PathBuf,
}

impl LastFile {
    pub fn new(path: impl Into<PathBuf>) -> LastFile {
        LastFile { path: path.into() }
    }
}

impl LastStore for LastFile {
    fn load(&self) -> Result<Accounts, StoreError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Accounts::new()),
            Err(error) => return Err(error.into()),
        };
        let held: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let accounts = held.get("accounts").and_then(Value::as_object);
        Ok(accounts
            .into_iter()
            .flatten()
            .filter_map(|(agent, account)| Some((agent.clone(), decode(account)?)))
            .collect())
    }

    fn save(&self, accounts: &Accounts) -> Result<(), StoreError> {
        let accounts = accounts.iter().map(|(agent, known)| (agent.as_str(), encode(known))).collect();
        let text = serde_json::to_vec(&FileOnDisk { version: VERSION, accounts }).map_err(io::Error::from)?;
        Ok(write_atomic(&self.path, &text)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As 0.38.9 wrote it.
    const WRITTEN_BEFORE: &str = r#"{"version":1,"accounts":{
        "claude":{"kind":"reported","windows":[
            {"usedPct":42.5,"resetsAt":2000,"windowMinutes":300,"readBy":900},
            {"usedPct":7,"resetsAt":null,"windowMinutes":10080,"startsAt":100,"scope":"opus","meter":"seven_day","readAt":800,"readBy":810,"parts":[{"name":"a","usedPct":3}]}
        ],"reportedAt":900,"sourcePaneId":"","extraUsage":{"currency":"USD","usedThisMonth":1.5,"monthlyCap":null,"readAt":850},"statedAt":850},
        "kimi":{"kind":"reported","windows":[],"reportedAt":900,"sourcePaneId":"","statedAt":null}
    }}"#;

    fn window(used_pct: f64, length_ms: i64) -> AccountWindow {
        AccountWindow {
            meter: None,
            scope: None,
            period: Period { length_ms: Some(length_ms), starts_at: None, resets_at: None },
            used_pct,
            parts: vec![],
            read_at: 900,
            read_by: None,
        }
    }

    fn held() -> Accounts {
        let claude = Account::Reported {
            windows: vec![
                AccountWindow {
                    period: Period { length_ms: Some(18_000_000), starts_at: None, resets_at: Some(2_000) },
                    read_by: Some(900),
                    ..window(42.5, 0)
                },
                AccountWindow {
                    meter: Some("seven_day".into()),
                    scope: Some("opus".into()),
                    period: Period { length_ms: Some(604_800_000), starts_at: Some(100), resets_at: None },
                    parts: vec![Part { name: "a".into(), used_pct: 3.0 }],
                    read_at: 800,
                    read_by: Some(810),
                    ..window(7.0, 0)
                },
            ],
            extra: Some(Extra { currency: "USD".into(), used_this_month: 1.5, monthly_cap: None, balance: None, read_at: 850 }),
            at: 900,
            pane: None,
        };
        let kimi = Account::Reported { windows: vec![], extra: None, at: 900, pane: None };
        Accounts::from([
            ("claude".into(), Known { account: claude, stated_at: Some(850) }),
            ("kimi".into(), Known { account: kimi, stated_at: None }),
        ])
    }

    fn at(home: &tempfile::TempDir) -> LastFile {
        LastFile::new(home.path().join(LAST_FILE))
    }

    fn read(text: &str) -> Accounts {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(LAST_FILE), text).unwrap();
        at(&home).load().unwrap()
    }

    #[test]
    fn a_file_written_before_reads_and_goes_on_in_the_same_form() {
        assert_eq!(read(WRITTEN_BEFORE), held());
        let home = tempfile::tempdir().unwrap();
        assert_eq!(at(&home).load(), Ok(Accounts::new()), "no file holds none");
        at(&home).save(&held()).unwrap();
        assert_eq!(at(&home).load(), Ok(held()));
        let written: Value = serde_json::from_slice(&fs::read(home.path().join(LAST_FILE)).unwrap()).unwrap();
        let before: Value = serde_json::from_str(WRITTEN_BEFORE).unwrap();
        let fields = |file: &Value, at: &str| -> Vec<String> {
            let mut fields: Vec<String> = file.pointer(at).unwrap().as_object().unwrap().keys().cloned().collect();
            fields.sort();
            fields
        };
        for at in ["", "/accounts/claude", "/accounts/claude/windows/0", "/accounts/claude/windows/1", "/accounts/claude/extraUsage", "/accounts/kimi"] {
            assert_eq!(fields(&written, at), fields(&before, at), "{at}");
        }
    }

    #[test]
    fn what_does_not_read_is_left_out_alone() {
        let account = |windows: &str, rest: &str| format!(r#"{{"accounts":{{"a":{{"kind":"reported","reportedAt":900,"windows":[{windows}]{rest}}}}}}}"#);
        let good = r#"{"usedPct":1,"windowMinutes":300}"#;
        let stated = |text: String| read(&text).get("a").map(|known| known.stated_at);
        assert_eq!(stated(account(good, "")), Some(Some(900)), "written before the time was kept");
        assert_eq!(stated(account(good, r#","statedAt":950"#)), Some(Some(900)), "no later than its report");
        assert_eq!(stated(account(&format!(r#"{good},{{"usedPct":"x"}}"#), "")), Some(None), "it no longer states them all");
        assert_eq!(stated(account(r#"{"usedPct":1,"meter":7}"#, "")), None, "it lost all it had");
        for damaged in ["", "[]", "{", r#"{"accounts":[]}"#, r#"{"accounts":{"a":{"kind":"unavailable","reportedAt":1}}}"#] {
            assert_eq!(read(damaged), Accounts::new(), "{damaged}");
        }
    }

    #[test]
    fn what_does_not_read_in_a_window_or_beside_it_leaves_the_window() {
        let account = |extra: &str| {
            let windows = r#"[{"usedPct":120,"windowMinutes":300,"parts":[{"name":"good","usedPct":3},{"name":"bad"},{"usedPct":4}]}]"#;
            read(&format!(r#"{{"accounts":{{"a":{{"kind":"reported","reportedAt":900,"windows":{windows},"extraUsage":{extra}}}}}}}"#))
        };
        let whole = Extra { currency: "USD".into(), used_this_month: 1.5, monthly_cap: None, balance: None, read_at: 900 };
        for (extra, expected) in [
            (r#"{"currency":"USD","usedThisMonth":1.5,"monthlyCap":null}"#, Some(whole)),
            (r#"{"currency":"","usedThisMonth":1.5,"monthlyCap":null}"#, None),
            (r#"{"currency":"USD","usedThisMonth":1.5}"#, None),
        ] {
            let parts = vec![Part { name: "good".into(), used_pct: 3.0 }];
            let windows = vec![AccountWindow { parts, ..window(100.0, 18_000_000) }];
            let account_of = Account::Reported { windows, extra: expected, at: 900, pane: None };
            assert_eq!(account(extra), Accounts::from([("a".into(), Known { account: account_of, stated_at: Some(900) })]), "{extra}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_taken_for_an_empty_one() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join(LAST_FILE)).unwrap();
        assert!(at(&home).load().is_err());
    }
}

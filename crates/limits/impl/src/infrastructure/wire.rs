//! What crosses to the page and back: values and codes. Instants are
//! milliseconds since the epoch.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::form::WindowForm;
use crate::domain::account::{Account, AccountWindow, Extra, Known, Part};
use crate::domain::activity::Counters;
use crate::domain::alarms::Notice;
use crate::domain::burn::Point;
use crate::domain::forecast::{Forecast, Urgency};
use crate::domain::readings::{Claim, Witness};
use crate::domain::standing::{AccountStanding, AgentStanding, ExtraStanding, Standing, WindowStanding};
use crate::domain::window::Period;

const MINUTE_MS: f64 = 60_000.0;

/// What the page is told.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "limits/")]
pub enum LimitsTold {
    /// How every limit stands; null as long as that is not known.
    Standing { standing: Option<StandingForm> },
    /// Read the agent's limits, and answer by this attempt.
    Read {
        #[ts(type = "number")]
        attempt: u64,
        agent: String,
    },
    /// Tell the user of a limit about to run out, and answer by this attempt
    /// whether anything took it.
    Announce {
        #[ts(type = "number")]
        attempt: u64,
        notice: NoticeForm,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LimitsStanding")]
pub struct StandingForm {
    /// Only ever higher.
    #[ts(type = "number")]
    pub number: u64,
    /// The instant it was judged at: a countdown counts from here.
    #[ts(type = "number")]
    pub at: i64,
    pub agents: Vec<AgentForm>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "AgentLimits")]
pub struct AgentForm {
    pub agent: String,
    #[ts(type = "number")]
    pub reported_at: i64,
    /// Reported too long ago to be sure of.
    pub old: bool,
    pub account: AccountStandingForm,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "limits/", rename = "AccountLimits")]
pub enum AccountStandingForm {
    Reported {
        windows: Vec<WindowStandingForm>,
        #[ts(optional)]
        #[serde(skip_serializing_if = "Option::is_none")]
        extra_usage: Option<ExtraStandingForm>,
    },
    /// Billed by use: such an account has no windows.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "WindowStanding")]
pub struct WindowStandingForm {
    #[serde(flatten)]
    pub limit: WindowForm,
    /// Where it began, as its provider states it or its length tells; null
    /// where neither does.
    #[ts(type = "number | null")]
    pub begins_at: Option<i64>,
    #[ts(type = "number | null")]
    pub resets_at: Option<i64>,
    pub used_pct: f64,
    /// When it was read: before its account was reported, if the report
    /// named other windows alone.
    #[ts(type = "number")]
    pub read_at: i64,
    /// Read too long ago to be sure of.
    pub old: bool,
    /// Where the use went, as the provider tells it.
    pub parts: Vec<PartForm>,
    /// Its reset has passed, and what it says is of the run before.
    pub over: bool,
    pub forecast: ForecastForm,
    /// The readings of the present run.
    pub observed: Vec<PointForm>,
    /// Where the pace ends: at the limit, or at the reset before it.
    pub pace_ends: Option<PointForm>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "BurnValue")]
pub struct PointForm {
    #[ts(type = "number")]
    pub at: i64,
    pub used_pct: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LimitForecast")]
pub enum ForecastForm {
    Unknown,
    /// The readings contradict each other.
    Contradictory,
    Idle,
    Lasts {
        #[ts(type = "number")]
        out_at: i64,
        end_pct: f64,
    },
    Out {
        #[ts(type = "number")]
        out_at: i64,
        urgency: UrgencyForm,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LimitUrgency")]
pub enum UrgencyForm {
    /// So near the reset that it may as well not run out.
    TooClose,
    Warn,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LimitNotice")]
pub struct NoticeForm {
    #[serde(flatten)]
    pub limit: WindowForm,
    #[ts(type = "number")]
    pub out_at: i64,
    #[ts(type = "number | null")]
    pub resets_at: Option<i64>,
    /// The instant it was judged at: what is left counts from here.
    #[ts(type = "number")]
    pub judged_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LimitPart")]
pub struct PartForm {
    pub name: String,
    pub used_pct: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "ExtraUsageForm")]
pub struct ExtraForm {
    pub currency: String,
    pub used_this_month: f64,
    pub monthly_cap: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub balance: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "ExtraUsageStanding")]
pub struct ExtraStandingForm {
    #[serde(flatten)]
    pub extra: ExtraForm,
    /// When it was read, as of a window.
    #[ts(type = "number")]
    pub read_at: i64,
    pub old: bool,
}

/// An agent's account as its plugin reads it. Times may carry a fraction.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "limits/", rename = "AccountReport")]
pub enum AccountForm {
    Reported {
        windows: Vec<ReportedWindowForm>,
        reported_at: f64,
        /// It names some of the account's windows, not all of them.
        #[serde(default)]
        #[ts(optional, as = "Option<bool>")]
        partial: bool,
        #[serde(default)]
        #[ts(optional)]
        extra_usage: Option<ExtraForm>,
    },
    Unavailable { reported_at: f64 },
}

#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "ReportedWindow")]
pub struct ReportedWindowForm {
    pub used_pct: f64,
    pub resets_at: Option<f64>,
    pub window_minutes: Option<f64>,
    #[serde(default)]
    #[ts(optional)]
    pub starts_at: Option<f64>,
    #[serde(default)]
    #[ts(optional)]
    pub scope: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub meter: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub parts: Option<Vec<PartForm>>,
}

/// What a session said of its agent's account.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LimitsClaim")]
pub struct ClaimForm {
    pub agent: String,
    /// Null for a session's file read while no pane held it.
    pub pane: Option<String>,
    /// Null where the report held only its counters.
    pub account: Option<AccountForm>,
    pub witness: WitnessForm,
    /// Read from what the session's file already held.
    pub replay: bool,
    /// When the report says it was made.
    pub taken_at: Option<f64>,
}

/// What proves that a claim is news.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "limits/", rename = "ClaimWitness")]
pub enum WitnessForm {
    NotNeeded,
    /// The agent's claims need one, and this one came without.
    Missing,
    Seen { session: String, cost_usd: f64, api_ms: f64 },
}

impl From<&Standing> for StandingForm {
    fn from(standing: &Standing) -> StandingForm {
        StandingForm {
            number: standing.number,
            at: standing.at,
            agents: standing.agents.iter().map(AgentForm::from).collect(),
        }
    }
}

impl From<&AgentStanding> for AgentForm {
    fn from(standing: &AgentStanding) -> AgentForm {
        let account = match &standing.account {
            AccountStanding::Unavailable => AccountStandingForm::Unavailable,
            AccountStanding::Reported { windows, extra } => AccountStandingForm::Reported {
                windows: windows.iter().map(WindowStandingForm::from).collect(),
                extra_usage: extra.as_ref().map(ExtraStandingForm::from),
            },
        };
        AgentForm { agent: standing.agent.clone(), reported_at: standing.reported_at, old: standing.old, account }
    }
}

impl From<&WindowStanding> for WindowStandingForm {
    fn from(standing: &WindowStanding) -> WindowStandingForm {
        WindowStandingForm {
            limit: standing.limit.clone().into(),
            begins_at: standing.period.bounds().map(|bounds| bounds.from),
            resets_at: standing.period.resets_at,
            used_pct: standing.used_pct,
            read_at: standing.read_at,
            old: standing.old,
            parts: standing.parts.iter().map(|part| PartForm { name: part.name.clone(), used_pct: part.used_pct }).collect(),
            over: standing.over,
            forecast: standing.forecast.into(),
            observed: standing.burn.observed.iter().copied().map(PointForm::from).collect(),
            pace_ends: standing.burn.end.map(PointForm::from),
        }
    }
}

impl From<Point> for PointForm {
    fn from(point: Point) -> PointForm {
        PointForm { at: point.at, used_pct: point.used_pct }
    }
}

impl From<Forecast> for ForecastForm {
    fn from(forecast: Forecast) -> ForecastForm {
        match forecast {
            Forecast::Unknown => ForecastForm::Unknown,
            Forecast::Contradictory => ForecastForm::Contradictory,
            Forecast::Idle => ForecastForm::Idle,
            Forecast::Lasts { out_at, end_pct } => ForecastForm::Lasts { out_at, end_pct },
            Forecast::Out { out_at, urgency } => {
                let urgency = match urgency {
                    Urgency::TooClose => UrgencyForm::TooClose,
                    Urgency::Warn => UrgencyForm::Warn,
                    Urgency::Critical => UrgencyForm::Critical,
                };
                ForecastForm::Out { out_at, urgency }
            }
        }
    }
}

impl From<Notice> for NoticeForm {
    fn from(notice: Notice) -> NoticeForm {
        NoticeForm { limit: notice.limit.into(), out_at: notice.out_at, resets_at: notice.resets_at, judged_at: notice.judged_at }
    }
}

impl From<&ExtraStanding> for ExtraStandingForm {
    fn from(standing: &ExtraStanding) -> ExtraStandingForm {
        let ExtraStanding { extra, old } = standing;
        let form = ExtraForm {
            currency: extra.currency.clone(),
            used_this_month: extra.used_this_month,
            monthly_cap: extra.monthly_cap,
            balance: extra.balance,
        };
        ExtraStandingForm { extra: form, read_at: extra.read_at, old: *old }
    }
}

fn instant(at: f64) -> i64 {
    at as i64
}

impl From<AccountForm> for Known {
    fn from(form: AccountForm) -> Known {
        match form {
            AccountForm::Unavailable { reported_at } => {
                let at = instant(reported_at);
                Known { account: Account::Unavailable { at }, stated_at: Some(at) }
            }
            AccountForm::Reported { windows, reported_at, partial, extra_usage } => {
                let at = instant(reported_at);
                let extra = extra_usage.map(|extra| Extra {
                    currency: extra.currency,
                    used_this_month: extra.used_this_month,
                    monthly_cap: extra.monthly_cap,
                    balance: extra.balance,
                    read_at: at,
                });
                let windows = windows.into_iter().map(|window| account_window(window, at)).collect();
                Known { account: Account::Reported { windows, extra, at, pane: None }, stated_at: (!partial).then_some(at) }
            }
        }
    }
}

fn account_window(form: ReportedWindowForm, at: i64) -> AccountWindow {
    let parts = form.parts.unwrap_or_default();
    AccountWindow {
        meter: form.meter,
        scope: form.scope,
        period: Period {
            length_ms: form.window_minutes.map(|minutes| (minutes * MINUTE_MS).round() as i64),
            starts_at: form.starts_at.map(instant),
            resets_at: form.resets_at.map(instant),
        },
        used_pct: form.used_pct.clamp(0.0, 100.0),
        parts: parts.into_iter().map(|part| Part { name: part.name, used_pct: part.used_pct }).collect(),
        read_at: at,
        read_by: None,
    }
}

impl From<ClaimForm> for Claim {
    fn from(form: ClaimForm) -> Claim {
        Claim {
            agent: form.agent,
            pane: form.pane,
            known: form.account.map(Known::from),
            witness: match form.witness {
                WitnessForm::NotNeeded => Witness::NotNeeded,
                WitnessForm::Missing => Witness::Missing,
                WitnessForm::Seen { session, cost_usd, api_ms } => Witness::Seen(Counters { session, cost_usd, api_ms }),
            },
            replay: form.replay,
            taken_at: form.taken_at.map(instant),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::burn::Burn;
    use crate::domain::reading::{Filed, LimitWindow};

    /// The page draws a window from where it began and works nothing out.
    #[test]
    fn a_window_that_states_no_start_is_told_from_its_length() {
        let began = |starts_at: Option<i64>, length_ms: Option<i64>| {
            let standing = WindowStanding {
                limit: LimitWindow { agent: "claude".into(), length_ms, scope: None, filed: Filed::Position(0) },
                period: Period { length_ms, starts_at, resets_at: Some(20_000_000) },
                used_pct: 10.0,
                read_at: 19_000_000,
                old: false,
                parts: vec![],
                over: false,
                forecast: Forecast::Unknown,
                burn: Burn { observed: vec![], end: None },
            };
            serde_json::to_value(WindowStandingForm::from(&standing)).unwrap()["beginsAt"].as_i64()
        };
        assert_eq!(began(None, Some(18_000_000)), Some(2_000_000));
        assert_eq!(began(Some(5_000_000), Some(18_000_000)), Some(5_000_000));
        assert_eq!(began(None, None), None);
    }
}

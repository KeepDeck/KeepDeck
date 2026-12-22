//! Which model a booked key means, and what the model is called. A key is
//! booked as the agent said it, and stays so for good: one model may have
//! several, and every reader tells models apart by [`key`] and not by what
//! was booked.
//!
//! - WHO SERVED IT COUNTS: one model of two providers is two.
//! - A PLAN'S ID IS A MODEL OF ITS OWN, whatever it stood for at the time.
//! - A PROVIDER WRITTEN TWICE, "kimi-code/kimi-code/k3", is one: an agent
//!   once booked the whole key where its id belonged.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::pricing::Journal;

/// What tells one model from every other.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "ModelIdentity")]
pub struct Key {
    /// Who served it; none for usage booked under the name shown at the time.
    pub provider: Option<String>,
    /// The maker's key where a maker lists it, else a plan's id or the
    /// provider's own.
    pub id: String,
}

/// What a model is called, as one row of it has it. Of a model's rows the
/// newest with a name given tells it, else the newest one's bare id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name {
    /// By its maker or its plan; else it is the bare id.
    pub given: bool,
    pub text: String,
}

/// The model booked as `booked` at `at`; none when nobody said on which. At
/// another time the same key is the same model.
pub fn key(booked: &str, at: f64, journal: &Journal) -> Option<Key> {
    let booked = once(booked);
    let (provider, own) = split(booked);
    if own.is_empty() {
        return None;
    }
    let id = match journal.plan(booked) {
        Some((plan, _)) => plan,
        None => journal.resolve(booked, at).unwrap_or(own),
    };
    Some(Key { provider: provider.map(Into::into), id: id.into() })
}

/// What a row booked as `booked` calls its model. `listed` is the name its
/// maker's price list gave for the time of the row.
pub fn name(booked: &str, listed: Option<String>, journal: &Journal) -> Name {
    let booked = once(booked);
    // The list names the model that answered, which is not the plan.
    let given = match journal.plan(booked) {
        Some((_, plan)) => Some(plan.to_owned()),
        None => listed.filter(|name| !name.is_empty()),
    };
    Name { given: given.is_some(), text: given.unwrap_or_else(|| split(booked).1.to_owned()) }
}

/// The key with a provider written twice there once.
fn once(booked: &str) -> &str {
    match booked.split_once('/') {
        Some((provider, rest)) if rest.split_once('/').is_some_and(|(again, _)| again == provider) => rest,
        _ => booked,
    }
}

/// The provider of a key and what it calls the model. A key without a slash
/// is from before usage was booked per model, and has no provider.
fn split(booked: &str) -> (Option<&str>, &str) {
    match booked.split_once('/') {
        Some((provider, own)) => (Some(provider).filter(|provider| !provider.is_empty()), own),
        None => (None, booked),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::catalogue::{aliases, makers};
    use crate::domain::pricing::{Price, PriceRow, Rates};
    use std::collections::BTreeMap;

    /// The makers' lists hold these, each called as its key is.
    fn listing(models: &[&str]) -> Journal {
        let rates = Rates { input: 1.0, output: 1.0, cache_read: None, cache_write: None, cache_write_1h: None };
        let row = |model: &&str| PriceRow {
            model: (*model).into(),
            from: 0.0,
            name: Some(format!("name of {model}")),
            price: Price { rates: rates.clone(), tiers: Vec::new(), modes: BTreeMap::new() },
        };
        Journal::new(models.iter().map(row), makers().to_vec(), aliases().clone())
    }

    fn told(booked: &str, journal: &Journal) -> Option<(Option<String>, String)> {
        key(booked, 0.0, journal).map(|key| (key.provider, key.id))
    }

    fn model(provider: &str, id: &str) -> Option<(Option<String>, String)> {
        Some((Some(provider.into()), id.into()))
    }

    #[test]
    fn every_way_a_model_was_booked_at_one_provider_is_one_model() {
        let journal = listing(&["moonshotai/kimi-k3", "moonshotai/kimi-k3.1-pro"]);
        for booked in ["kimi-code/k3", "kimi-code/k3-256k", "kimi-code/kimi-k3", "kimi-code/kimi-code/k3"] {
            assert_eq!(told(booked, &journal), model("kimi-code", "moonshotai/kimi-k3"), "{booked}");
        }
        for booked in ["kimi-code/k3.1-pro", "kimi-code/kimi-code/k3.1-pro"] {
            assert_eq!(told(booked, &journal), model("kimi-code", "moonshotai/kimi-k3.1-pro"), "{booked}");
        }
    }

    #[test]
    fn one_model_of_two_providers_is_two() {
        let journal = listing(&["deepseek/deepseek-flash", "alibaba/qwen4-35b-a3b"]);
        assert_eq!(told("opencode/deepseek-v4.1-flash", &journal), model("opencode", "deepseek/deepseek-flash"));
        assert_eq!(told("opencode-go/deepseek-v4.1-flash", &journal), model("opencode-go", "deepseek/deepseek-flash"));
        assert_eq!(told("openrouter/qwen/qwen4-35b-a3b", &journal), model("openrouter", "alibaba/qwen4-35b-a3b"));
        assert_eq!(told("alibaba/qwen4-35b-a3b", &journal), model("alibaba", "alibaba/qwen4-35b-a3b"));
    }

    #[test]
    fn a_model_nobody_lists_stays_as_it_was_booked_but_for_a_provider_written_twice() {
        let journal = listing(&[]);
        assert_eq!(told("opencode/stealth/ox-alpha", &journal), model("opencode", "stealth/ox-alpha"));
        assert_eq!(told("kimi-code/new", &journal), model("kimi-code", "new"));
        assert_eq!(told("kimi-code/kimi-code/new", &journal), model("kimi-code", "new"));
        assert_eq!(told("kimi/kimi-code/new", &journal), model("kimi", "kimi-code/new"), "not the same word");
        assert_eq!(told("a/a/a/new", &journal), model("a", "a/new"), "once");
        assert_eq!(told("a/a", &journal), model("a", "a"), "a model called as its provider");
        assert_eq!(told("Claude Opus 4.5", &journal), Some((None, "Claude Opus 4.5".into())));
        assert_eq!(told("/odd", &journal), Some((None, "odd".into())), "no provider, not one without a name");
    }

    #[test]
    fn a_plans_id_is_one_model_at_all_times_and_never_the_one_it_stood_for() {
        let highspeed = "moonshotai/kimi-k2.7-code-highspeed";
        let journal = listing(&[highspeed]);
        let plan = model("kimi-code", "kimi-for-coding-highspeed");
        for at in [0.0, 1_900_000_000_000.0] {
            for booked in ["kimi-code/kimi-for-coding-highspeed", "kimi-code/kimi-code/kimi-for-coding-highspeed"] {
                assert_eq!(key(booked, at, &journal).map(|key| (key.provider, key.id)), plan, "{booked}");
            }
        }
        assert_eq!(told("kimi-code/kimi-k2.7-code-highspeed", &journal), model("kimi-code", highspeed));
        assert_eq!(told("kimi-code/kimi-code/kimi-for-coding", &journal), model("kimi-code", "kimi-for-coding"), "without a price too");
        // Whatever the list calls the model that answered.
        let name = name("kimi-code/kimi-for-coding-highspeed", Some("Kimi K2.7 Code HighSpeed".into()), &journal);
        assert_eq!(name, Name { given: true, text: "Kimi for Coding Highspeed".into() });
    }

    #[test]
    fn without_a_model_or_with_a_provider_alone_nobody_said_on_which() {
        for booked in ["", "anthropic/", "kimi-code/kimi-code/", "/"] {
            assert_eq!(key(booked, 0.0, &listing(&[])), None, "{booked:?}");
        }
    }

    #[test]
    fn a_model_without_a_name_is_called_by_its_bare_id() {
        let journal = listing(&["alibaba/qwen4-35b-a3b"]);
        let bare = |booked: &str| {
            let name = name(booked, None, &journal);
            assert!(!name.given, "{booked}");
            name.text
        };
        assert_eq!(bare("anthropic/claude-x-1"), "claude-x-1");
        assert_eq!(bare("openrouter/qwen/qwen4-35b-a3b"), "qwen/qwen4-35b-a3b", "as it was booked, not as its maker lists it");
        assert_eq!(bare("kimi-code/kimi-code/new"), "new");
        assert_eq!(bare("Claude Opus 4.5"), "Claude Opus 4.5");
        assert_eq!(name("anthropic/x", Some(String::new()), &journal).text, "x", "an empty name is none");
        assert_eq!(name("anthropic/x", Some("X".into()), &journal), Name { given: true, text: "X".into() });
    }
}

//! What usage costs: its tokens × the model maker's list price in effect
//! when the call happened.
//!
//! The ONE place a price is applied. The ledger stores tokens and never
//! money, and every reader gets its money from here at read time — so a
//! catalogue correction, or a model the catalogue learns late, re-prices the
//! past without a migration, and no second formula can drift from this one.
//!
//! Prices are USD per million tokens, as the catalogue (models.dev) states
//! them. A price is a [`Price`]: base rates, the long-context [`Tier`]s that
//! replace them past a prompt size, and the service-tier modes (claude's
//! fast mode, OpenAI's priority) that replace them for a call made in that
//! mode. A model's prices over time are its [`PriceRow`]s; the
//! [`Journal`] holds them all and answers "what did this cost".

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::domain::model::{Classes, TokenCounts};

/// Catalogue prices are per this many tokens.
pub const PER_TOKENS: f64 = 1_000_000.0;

/// Anthropic bills a cache write held for one hour at twice the model's base
/// input price (its published rule; the 5-minute write is 1.25×). The live
/// catalogue states only the 5-minute rate, so a row learned from it leans on
/// this — and only Anthropic models write 1-hour caches at all.
pub const ONE_HOUR_WRITE_FACTOR: f64 = 2.0;

/// One set of per-class rates, USD per million tokens. `input` and `output`
/// are always known; a cache rate the catalogue does not state is `None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: Option<f64>,
    #[serde(default)]
    pub cache_write: Option<f64>,
    #[serde(default, rename = "cacheWrite1h")]
    pub cache_write_1h: Option<f64>,
}

/// Rates that replace the base ones for a call whose prompt is larger than
/// `over` tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier {
    pub over: u64,
    #[serde(flatten)]
    pub rates: Rates,
}

/// A model's whole price at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Price {
    #[serde(flatten)]
    pub rates: Rates,
    #[serde(default)]
    pub tiers: Vec<Tier>,
    /// By the catalogue's mode name ("fast", "ultrafast") — the name a call
    /// records as its mode.
    #[serde(default)]
    pub modes: BTreeMap<String, Rates>,
}

/// A model's price from `from` (unix ms) until its next row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceRow {
    /// The maker's key: `<maker provider>/<model id>`.
    pub model: String,
    pub from: f64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(flatten)]
    pub price: Price,
}

/// How much a priced figure can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostBasis {
    /// The maker's list price in effect at the time, every class stated.
    Estimated,
    /// Priced, but by a stand-in somewhere: the earliest known price for usage
    /// older than it, base rates for a mode or tier the row does not carry, or
    /// the input rate for a cache class the catalogue does not price.
    Approximate,
    /// No price known for this model: shown as "—", never as $0.
    Unpriced,
}

/// One priced figure: its cost (absent when unpriced), how far to trust it,
/// the model's display name when the catalogue knows the model, and what its
/// cache reads saved.
#[derive(Debug, Clone, PartialEq)]
pub struct Priced {
    /// What each class of its tokens cost.
    pub costs: Option<Classes<f64>>,
    /// The sum of them.
    pub cost_usd: Option<f64>,
    pub basis: CostBasis,
    pub name: Option<String>,
    /// How much less the cache reads cost than the same tokens as fresh
    /// input would have, at the same price — an estimate of what the cache
    /// saved, never a bill. Absent exactly when the cost is: an unpriced
    /// row saved an unknown amount, not nothing.
    pub saved_usd: Option<f64>,
}

/// What to price: tokens a model spent at `at` (unix ms), in `mode` (empty
/// for the standard service tier), each call's prompt past `tier` tokens (see
/// [`Journal::tier_of`]). `model` is the key as the usage was booked —
/// `<provider>/<model>`, the provider being whoever the agent said served it.
#[derive(Debug, Clone, Copy)]
pub struct Usage<'a> {
    pub model: &'a str,
    pub mode: &'a str,
    pub tier: u64,
    pub at: f64,
    pub tokens: &'a TokenCounts,
}

/// The model behind an id its maker does not list.
#[derive(Debug, Clone, PartialEq)]
pub enum Alias {
    /// Always the same one, by its maker's key.
    Fixed { model: String },
    /// A plan's own id: which model it serves changes over time, and what it
    /// is called does not.
    Dated { name: String, models: Vec<Served> },
}

/// The model a plan's id stands for from `from` (unix ms) until the next.
#[derive(Debug, Clone, PartialEq)]
pub struct Served {
    pub from: f64,
    /// By its maker's key.
    pub model: String,
}

impl Alias {
    /// The model it stood for at `at`; none before the first one known.
    fn at(&self, at: f64) -> Option<&str> {
        match self {
            Alias::Fixed { model } => Some(model),
            Alias::Dated { models, .. } => models.iter().rev().find(|served| served.from <= at).map(|served| served.model.as_str()),
        }
    }
}

/// Every known price, by maker key, oldest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Journal {
    rows: BTreeMap<String, Vec<PriceRow>>,
    makers: Vec<String>,
    aliases: BTreeMap<String, Alias>,
}

impl Journal {
    /// `makers` in resolve preference order — see [`crate::domain::catalogue::makers`];
    /// `aliases` by the id a provider books, a dated one's models oldest
    /// first — see [`crate::domain::catalogue::aliases`].
    pub fn new(
        rows: impl IntoIterator<Item = PriceRow>,
        makers: Vec<String>,
        aliases: BTreeMap<String, Alias>,
    ) -> Self {
        let mut by_model: BTreeMap<String, Vec<PriceRow>> = BTreeMap::new();
        for row in rows {
            by_model.entry(row.model.clone()).or_default().push(row);
        }
        for rows in by_model.values_mut() {
            rows.sort_by(|a, b| a.from.total_cmp(&b.from));
        }
        Self { rows: by_model, makers, aliases }
    }

    /// The journal with `rows` added. A price it already holds for a model
    /// from the same instant on stays as it was.
    pub fn with(&self, rows: &[PriceRow]) -> Self {
        let mut journal = self.clone();
        for row in rows {
            let held = journal.rows.entry(row.model.clone()).or_default();
            let at = held.partition_point(|other| other.from < row.from);
            if held.get(at).is_none_or(|other| other.from != row.from) {
                held.insert(at, row.clone());
            }
        }
        journal
    }

    /// The newest row of each model — what a fresh catalogue is compared to.
    pub fn latest(&self, model: &str) -> Option<&PriceRow> {
        self.rows.get(model).and_then(|rows| rows.last())
    }

    /// The maker key a model booked at `at` is priced under, or None when no
    /// maker lists it.
    ///
    /// A booked key names whoever SERVED the call: claude's is the maker
    /// already (`anthropic/claude-opus-5-5`), but opencode books its own
    /// provider (`zai-coding-plan/glm-5.3`, `openrouter/x-ai/grok-4.6`). The
    /// list price is the maker's: a maker provider is priced from its own
    /// list, and a non-maker provider resolves by the model id among the
    /// makers, in preference order — or, when no maker lists that id, by the
    /// alias its maker lists the same model under ("k3" → `moonshotai/kimi-k3`).
    /// What a plan's id stands for depends on `at`, and on nothing else here.
    /// The id is never rewritten into a "similar" model, nor priced at
    /// another maker's rate: an id its maker does not list, or no maker
    /// lists under any name, is unpriced.
    pub fn resolve(&self, booked: &str, at: f64) -> Option<&str> {
        let (provider, model) = booked.split_once('/')?;
        let mut ids = vec![model];
        if let Some((_, last)) = model.rsplit_once('/') {
            ids.push(last);
        }
        let own = self.makers.iter().position(|maker| maker == provider);
        let makers = match own {
            Some(own) => &self.makers[own..=own],
            None => &self.makers[..],
        };
        let listed = ids.iter().find_map(|id| {
            makers
                .iter()
                .find_map(|maker| self.rows.get_key_value(&format!("{maker}/{id}")))
                .map(|(key, _)| key.as_str())
        });
        if listed.is_some() || own.is_some() {
            return listed;
        }
        ids.iter()
            .find_map(|id| self.aliases.get(*id))
            .and_then(|alias| self.rows.get_key_value(alias.at(at)?))
            .map(|(key, _)| key.as_str())
    }

    /// The plan a booked key names by its last part: its id, and what it is
    /// called.
    pub fn plan(&self, booked: &str) -> Option<(&str, &str)> {
        let last = booked.rsplit_once('/').map_or(booked, |(_, last)| last);
        match self.aliases.get_key_value(last)? {
            (id, Alias::Dated { name, .. }) => Some((id, name)),
            (_, Alias::Fixed { .. }) => None,
        }
    }

    /// The row in effect at `at`, and whether `at` predates every row (the
    /// earliest row then stands in for it).
    fn row_at(&self, key: &str, at: f64) -> Option<(&PriceRow, bool)> {
        let rows = self.rows.get(key)?;
        let first = rows.first()?;
        if at < first.from {
            return Some((first, true));
        }
        rows.iter().rev().find(|row| row.from <= at).map(|row| (row, false))
    }

    /// The highest long-context threshold a call with `prompt` tokens is past,
    /// by the price in effect at `at`; 0 when it is past none. Decided when
    /// the call is booked: a bucket of summed calls no longer knows any one
    /// call's prompt. A model with no price yet may turn out to have any
    /// threshold, so it is held against those of every model here, and
    /// [`Journal::price`] picks the rates once the price is known.
    pub fn tier_of(&self, booked: &str, at: f64, prompt: f64) -> u64 {
        match self.resolve(booked, at).and_then(|key| self.row_at(key, at)) {
            Some((row, _)) => highest_passed([row], prompt),
            None => highest_passed(self.rows.values().flatten(), prompt),
        }
    }

    /// What `usage` cost.
    pub fn price(&self, usage: Usage<'_>) -> Priced {
        let Some(key) = self.resolve(usage.model, usage.at) else {
            return unpriced();
        };
        let Some((row, before_first)) = self.row_at(key, usage.at) else {
            return unpriced();
        };
        let (rates, stood_in) = rates_for(&row.price, usage.mode, usage.tier);
        let (costs, class_stood_in) = costs_of(usage.tokens, &rates);
        let approximate = before_first || stood_in || class_stood_in;
        Priced {
            costs: Some(costs),
            cost_usd: Some(costs.total()),
            basis: if approximate {
                CostBasis::Approximate
            } else {
                CostBasis::Estimated
            },
            name: row.name.clone(),
            saved_usd: Some(cache_saving(usage.tokens, &rates)),
        }
    }
}

/// The highest threshold in `rows` that `prompt` is past, or 0.
fn highest_passed<'a>(rows: impl IntoIterator<Item = &'a PriceRow>, prompt: f64) -> u64 {
    let overs = rows.into_iter().flat_map(|row| &row.price.tiers).map(|tier| tier.over);
    overs.filter(|over| prompt > *over as f64).max().unwrap_or(0)
}

fn unpriced() -> Priced {
    Priced {
        costs: None,
        cost_usd: None,
        basis: CostBasis::Unpriced,
        name: None,
        saved_usd: None,
    }
}

/// What the cache reads saved: each read token costs the cache-read rate
/// instead of the input rate. Reads only — a cache write is spent ahead of a
/// saving, not one. A model with no stated read rate bills reads at the
/// input rate (see [`costs_of`]), so they save nothing.
fn cache_saving(tokens: &TokenCounts, rates: &Rates) -> f64 {
    let reads = tokens.cache_read.unwrap_or(0.0).max(0.0);
    let Some(read_rate) = rates.cache_read else {
        return 0.0;
    };
    (reads * (rates.input - read_rate)).max(0.0) / PER_TOKENS
}

/// The rates a call in `mode` past `tier` pays, and whether a stand-in was
/// needed. The prompt was past `tier`, so past every threshold up to it: the
/// highest of those the price has applies. With none, or for a mode the price
/// does not carry, the base rates stand in. A mode past a tier pays the
/// tier's rates scaled by the mode's factor over the base input — the
/// catalogue states a mode's rates for the base tier only.
fn rates_for(price: &Price, mode: &str, tier: u64) -> (Rates, bool) {
    let tiered = if tier == 0 {
        Some(&price.rates)
    } else {
        price.tiers.iter().filter(|t| t.over <= tier).max_by_key(|t| t.over).map(|t| &t.rates)
    };
    let (rates, mut stood_in) = match tiered {
        Some(rates) => (rates.clone(), false),
        None => (price.rates.clone(), true),
    };
    if mode.is_empty() {
        return (rates, stood_in);
    }
    let Some(moded) = price.modes.get(mode) else {
        return (rates, true);
    };
    if tier == 0 || stood_in {
        return (moded.clone(), stood_in);
    }
    if price.rates.input <= 0.0 {
        stood_in = true;
        return (rates, stood_in);
    }
    (scaled(&rates, moded.input / price.rates.input), stood_in)
}

fn scaled(rates: &Rates, factor: f64) -> Rates {
    Rates {
        input: rates.input * factor,
        output: rates.output * factor,
        cache_read: rates.cache_read.map(|rate| rate * factor),
        cache_write: rates.cache_write.map(|rate| rate * factor),
        cache_write_1h: rates.cache_write_1h.map(|rate| rate * factor),
    }
}

/// Tokens × rates, class by class, and whether a class the tokens use had no
/// stated rate.
///
/// The classes are the canonical ones every agent's usage is mapped into
/// before it is booked: `input` is fresh input only, `output` is everything
/// billed as output (reasoning included — `reasoning` is a share of it, shown
/// and never priced again). A cache class the catalogue does not price is
/// billed at the input rate, never at zero; the 1-hour write falls back to
/// Anthropic's rule.
fn costs_of(tokens: &TokenCounts, rates: &Rates) -> (Classes<f64>, bool) {
    let mut stood_in = false;
    let mut class = |count: Option<f64>, rate: Option<f64>, fallback: f64, flags: bool| {
        let count = count.unwrap_or(0.0);
        if count <= 0.0 {
            return 0.0;
        }
        let rate = rate.unwrap_or_else(|| {
            stood_in |= flags;
            fallback
        });
        count * rate / PER_TOKENS
    };
    let one_hour = rates.input * ONE_HOUR_WRITE_FACTOR;
    let costs = Classes {
        input: class(tokens.input, Some(rates.input), rates.input, false),
        output: class(tokens.output, Some(rates.output), rates.output, false),
        cache_writes: class(tokens.cache_write, rates.cache_write, rates.input, true)
            + class(tokens.cache_write_1h, rates.cache_write_1h, one_hour, false),
        cache_reads: class(tokens.cache_read, rates.cache_read, rates.input, true),
    };
    (costs, stood_in)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: f64 = 86_400_000.0;

    fn rates(input: f64, output: f64, read: f64, write: f64) -> Rates {
        Rates {
            input,
            output,
            cache_read: Some(read),
            cache_write: Some(write),
            cache_write_1h: None,
        }
    }

    fn row(model: &str, from: f64, price: Price) -> PriceRow {
        PriceRow {
            model: model.into(),
            from,
            name: Some(format!("name of {model}")),
            price,
        }
    }

    fn plain(rates: Rates) -> Price {
        Price {
            rates,
            tiers: Vec::new(),
            modes: BTreeMap::new(),
        }
    }

    fn journal(rows: Vec<PriceRow>) -> Journal {
        Journal::new(
            rows,
            vec!["zai".into(), "zhipuai".into(), "anthropic".into(), "moonshotai".into(), "openai".into()],
            BTreeMap::from([("k3".to_string(), Alias::Fixed { model: "moonshotai/kimi-k3".into() })]),
        )
    }

    /// A plan's id that stood for `old` from the second day and stands for
    /// `new` from the tenth.
    fn plan(rows: Vec<PriceRow>) -> Journal {
        let models = [(2.0, "moonshotai/old"), (10.0, "moonshotai/new")].map(|(day, model)| Served { from: day * DAY, model: model.into() });
        let alias = Alias::Dated { name: "The Plan".into(), models: models.into() };
        Journal::new(rows, vec!["moonshotai".into()], BTreeMap::from([("plan".to_string(), alias)]))
    }

    fn tokens(input: f64, output: f64, read: f64, write: f64, write_1h: f64) -> TokenCounts {
        TokenCounts {
            input: Some(input),
            output: Some(output),
            cache_read: Some(read),
            cache_write: Some(write),
            cache_write_1h: Some(write_1h),
            ..TokenCounts::default()
        }
    }

    fn usage<'a>(model: &'a str, at: f64, tokens: &'a TokenCounts) -> Usage<'a> {
        Usage { model, mode: "", tier: 0, at, tokens }
    }

    #[test]
    fn each_class_has_a_cost_of_its_own_and_they_add_up_to_the_whole() {
        let j = journal(vec![row("anthropic/opus", 0.0, plain(rates(4.0, 20.0, 0.2, 5.0)))]);
        let t = TokenCounts { reasoning: Some(400_000.0), ..tokens(1_000_000.0, 500_000.0, 3_000_000.0, 200_000.0, 250_000.0) };
        let priced = j.price(usage("anthropic/opus", DAY, &t));
        let costs = priced.costs.unwrap();
        // Both kinds of write are one class, and reasoning is in the output.
        let expected = Classes { input: 4.0, output: 10.0, cache_writes: 1.0 + 2.0, cache_reads: 0.6 };
        let off = costs.with(expected, |is, should: f64| (is - should).abs());
        assert!(off.total() < 1e-12, "{costs:?}");
        assert_eq!(priced.cost_usd, Some(costs.total()));
        assert_eq!(j.price(usage("anthropic/unknown", DAY, &t)).costs, None, "no price is no cost, not one of zero");
    }

    #[test]
    fn a_one_hour_write_without_a_rate_is_twice_the_input_and_stays_estimated() {
        let j = journal(vec![row("anthropic/opus", 0.0, plain(rates(4.0, 20.0, 0.2, 5.0)))]);
        let t = tokens(0.0, 0.0, 0.0, 0.0, 1_000_000.0);
        let priced = j.price(usage("anthropic/opus", DAY, &t));
        assert_eq!(priced.cost_usd, Some(8.0));
        assert_eq!(priced.basis, CostBasis::Estimated);
    }

    #[test]
    fn a_stated_one_hour_rate_wins_over_the_rule() {
        let mut r = rates(4.0, 20.0, 0.2, 5.0);
        r.cache_write_1h = Some(9.0);
        let j = journal(vec![row("anthropic/opus", 0.0, plain(r))]);
        let t = tokens(0.0, 0.0, 0.0, 0.0, 1_000_000.0);
        assert_eq!(j.price(usage("anthropic/opus", DAY, &t)).cost_usd, Some(9.0));
    }

    #[test]
    fn an_unpriced_cache_class_bills_at_the_input_rate_and_is_approximate() {
        let mut r = rates(1.4, 4.4, 0.26, 0.0);
        r.cache_write = None;
        let j = journal(vec![row("zai/glm", 0.0, plain(r))]);
        let t = tokens(0.0, 0.0, 0.0, 1_000_000.0, 0.0);
        let priced = j.price(usage("zai/glm", DAY, &t));
        assert_eq!(priced.cost_usd, Some(1.4));
        assert_eq!(priced.basis, CostBasis::Approximate);
    }

    #[test]
    fn an_unpriced_class_with_no_tokens_does_not_make_the_figure_approximate() {
        let mut r = rates(1.4, 4.4, 0.26, 0.0);
        r.cache_write = None;
        let j = journal(vec![row("zai/glm", 0.0, plain(r))]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(j.price(usage("zai/glm", DAY, &t)).basis, CostBasis::Estimated);
    }

    #[test]
    fn the_price_in_effect_at_the_time_applies_not_the_newest() {
        let j = journal(vec![
            row("anthropic/opus", 0.0, plain(rates(5.0, 25.0, 0.5, 6.25))),
            row("anthropic/opus", 10.0 * DAY, plain(rates(4.0, 20.0, 0.2, 5.0))),
        ]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!(j.price(usage("anthropic/opus", 5.0 * DAY, &t)).cost_usd, Some(5.0));
        assert_eq!(j.price(usage("anthropic/opus", 10.0 * DAY, &t)).cost_usd, Some(4.0));
        assert_eq!(j.price(usage("anthropic/opus", 20.0 * DAY, &t)).cost_usd, Some(4.0));
    }

    #[test]
    fn usage_older_than_every_price_takes_the_earliest_and_is_approximate() {
        let j = journal(vec![row("anthropic/opus", 10.0 * DAY, plain(rates(4.0, 20.0, 0.2, 5.0)))]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let priced = j.price(usage("anthropic/opus", DAY, &t));
        assert_eq!(priced.cost_usd, Some(4.0));
        assert_eq!(priced.basis, CostBasis::Approximate);
    }

    #[test]
    fn an_unknown_model_is_unpriced_not_free() {
        let j = journal(vec![row("anthropic/opus", 0.0, plain(rates(4.0, 20.0, 0.2, 5.0)))]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let priced = j.price(usage("kimi-code/kimi-for-coding", DAY, &t));
        assert_eq!(priced.cost_usd, None);
        assert_eq!(priced.basis, CostBasis::Unpriced);
        assert_eq!(priced.saved_usd, None, "an unpriced row saved an unknown amount, not nothing");
    }

    #[test]
    fn cache_reads_save_the_gap_to_the_input_rate_and_writes_save_nothing() {
        let j = journal(vec![row("anthropic/opus", 0.0, plain(rates(4.0, 20.0, 0.2, 5.0)))]);
        let reads = tokens(0.0, 0.0, 1_000_000.0, 0.0, 0.0);
        assert_eq!(j.price(usage("anthropic/opus", DAY, &reads)).saved_usd, Some(4.0 - 0.2));
        let writes = tokens(0.0, 0.0, 0.0, 1_000_000.0, 1_000_000.0);
        assert_eq!(j.price(usage("anthropic/opus", DAY, &writes)).saved_usd, Some(0.0));
    }

    #[test]
    fn reads_billed_at_the_input_rate_save_nothing() {
        let mut r = rates(4.0, 20.0, 0.2, 5.0);
        r.cache_read = None;
        let j = journal(vec![row("anthropic/opus", 0.0, plain(r))]);
        let reads = tokens(0.0, 0.0, 1_000_000.0, 0.0, 0.0);
        let priced = j.price(usage("anthropic/opus", DAY, &reads));
        assert_eq!(priced.saved_usd, Some(0.0));
        assert_eq!(priced.basis, CostBasis::Approximate);
    }

    #[test]
    fn a_reseller_resolves_to_the_maker_by_model_id_in_preference_order() {
        let j = journal(vec![
            row("zhipuai/glm-5.3", 0.0, plain(rates(1.2, 4.2, 0.3, 0.0))),
            row("zai/glm-5.3", 0.0, plain(rates(1.4, 4.4, 0.26, 0.0))),
        ]);
        assert_eq!(j.resolve("zai-coding-plan/glm-5.3", DAY), Some("zai/glm-5.3"));
        assert_eq!(j.resolve("zhipuai/glm-5.3", DAY), Some("zhipuai/glm-5.3"));
        assert_eq!(j.resolve("openrouter/z-ai/glm-5.3", DAY), Some("zai/glm-5.3"));
        assert_eq!(j.resolve("zai/glm-5.4", DAY), None);
        assert_eq!(j.resolve("no-slash", DAY), None);
    }

    #[test]
    fn an_id_no_maker_lists_resolves_by_the_alias_its_maker_lists_it_under() {
        let j = journal(vec![
            row("moonshotai/kimi-k3", 0.0, plain(rates(3.0, 15.0, 0.3, 3.0))),
            row("zai/k3", 0.0, plain(rates(9.0, 9.0, 9.0, 9.0))),
        ]);
        assert_eq!(j.resolve("kimi-code/kimi-k3", DAY), Some("moonshotai/kimi-k3"));
        assert_eq!(j.resolve("opencode/k3", DAY), Some("zai/k3"), "an id a maker lists itself is that maker's");
        let j = journal(vec![row("moonshotai/kimi-k3", 0.0, plain(rates(3.0, 15.0, 0.3, 3.0)))]);
        assert_eq!(j.resolve("kimi-code/k3", DAY), Some("moonshotai/kimi-k3"));
        assert_eq!(j.resolve("moonshotai/k3", DAY), None, "a maker's own id is its own, never an alias");
        assert_eq!(j.resolve("kimi-code/k4", DAY), None);
    }

    #[test]
    fn a_plans_id_is_priced_and_tiered_as_the_model_it_stood_for_then() {
        let tiered = |input: f64, over| Price { tiers: vec![Tier { over, rates: rates(input * 2.0, 1.0, 1.0, 1.0) }], ..plain(rates(input, 1.0, 1.0, 1.0)) };
        let j = plan(vec![row("moonshotai/old", 0.0, tiered(1.0, 100)), row("moonshotai/new", 0.0, tiered(5.0, 300))]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let at = |day: f64| {
            let used = j.price(usage("kimi-code/plan", day * DAY, &t));
            (used.cost_usd, used.basis, j.tier_of("kimi-code/kimi-code/plan", day * DAY, 200.0), j.tier_of("kimi-code/plan", day * DAY, 400.0))
        };
        assert_eq!(at(2.0), (Some(1.0), CostBasis::Estimated, 100, 100), "from that very moment");
        assert_eq!(at(9.99), (Some(1.0), CostBasis::Estimated, 100, 100));
        assert_eq!(at(10.0), (Some(5.0), CostBasis::Estimated, 0, 300));
        assert_eq!(at(99.0), (Some(5.0), CostBasis::Estimated, 0, 300));
        assert_eq!(at(1.99), (None, CostBasis::Unpriced, 100, 300), "nobody knows what it stood for");
    }

    #[test]
    fn a_plans_id_gets_a_cost_for_its_old_calls_once_its_model_has_a_price() {
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let j = plan(vec![row("moonshotai/old", 0.0, plain(rates(1.0, 1.0, 1.0, 1.0)))]);
        assert_eq!(j.price(usage("kimi-code/plan", 20.0 * DAY, &t)).cost_usd, None, "never the price of the one before");
        let j = j.with(&[row("moonshotai/new", 50.0 * DAY, plain(rates(7.0, 1.0, 1.0, 1.0)))]);
        let priced = j.price(usage("kimi-code/plan", 20.0 * DAY, &t));
        assert_eq!((priced.cost_usd, priced.basis), (Some(7.0), CostBasis::Approximate));
    }

    #[test]
    fn a_maker_is_priced_from_its_own_list_only() {
        // zhipuai does not list glm-5.2; zai does. A maker that served a
        // model it does not list is not priced at another maker's rate.
        let j = journal(vec![row("zai/glm-5.2", 0.0, plain(rates(1.0, 3.0, 0.2, 0.0)))]);
        assert_eq!(j.resolve("zhipuai/glm-5.2", DAY), None);
        assert_eq!(j.resolve("zai/glm-5.2", DAY), Some("zai/glm-5.2"));
    }

    #[test]
    fn a_tier_replaces_the_base_rates_past_its_threshold() {
        let price = Price {
            rates: rates(2.0, 10.0, 0.1, 2.5),
            tiers: vec![Tier { over: 272_000, rates: rates(4.0, 15.0, 0.2, 5.0) }],
            modes: BTreeMap::new(),
        };
        let j = journal(vec![row("openai/sol", 0.0, price)]);
        assert_eq!(j.tier_of("openai/sol", DAY, 272_000.0), 0);
        assert_eq!(j.tier_of("openai/sol", DAY, 272_001.0), 272_000);
        assert_eq!(j.tier_of("openrouter/sol", DAY, 272_001.0), 272_000, "a reseller resolves to the maker");
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let priced = j.price(Usage { tier: 272_000, ..usage("openai/sol", DAY, &t) });
        assert_eq!(priced.cost_usd, Some(4.0));
        assert_eq!(priced.basis, CostBasis::Estimated);
    }

    #[test]
    fn a_long_prompt_booked_before_its_model_had_a_price_pays_the_rates_past_the_threshold_once_it_has_one() {
        let tiered = |overs: &[u64]| Price {
            tiers: overs.iter().map(|over| Tier { over: *over, rates: rates(*over as f64, 1.0, 1.0, 1.0) }).collect(),
            ..plain(rates(2.0, 1.0, 1.0, 1.0))
        };
        // What other models have; one of them had another before.
        let j = journal(vec![
            row("openai/sol", 0.0, tiered(&[200])),
            row("openai/sol", 5.0 * DAY, tiered(&[272])),
            row("zai/glm", 0.0, tiered(&[32, 128])),
        ]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let cost = |prompt: f64, overs: &[u64]| {
            let tier = j.tier_of("openai/new", DAY, prompt);
            let priced = j.with(&[row("openai/new", 9.0 * DAY, tiered(overs))]);
            priced.price(Usage { tier, ..usage("openai/new", DAY, &t) }).cost_usd
        };
        assert_eq!(cost(273.0, &[272]), Some(272.0));
        assert_eq!(cost(272.0, &[272]), Some(2.0), "at the threshold is not past it");
        assert_eq!(cost(201.0, &[200]), Some(200.0), "a threshold of an older price counts too");
        assert_eq!(cost(900.0, &[128, 200, 500]), Some(200.0), "past 272 for certain, past 500 for all anybody knows");
        assert_eq!(cost(900.0, &[200, 128]), Some(200.0), "in whatever order they are stated");
        assert_eq!(cost(900.0, &[]), Some(2.0));
        assert_eq!(cost(20.0, &[32]), Some(2.0));
    }

    #[test]
    fn a_tier_the_price_no_longer_carries_falls_back_to_base_approximately() {
        let j = journal(vec![row("openai/sol", 0.0, plain(rates(2.0, 10.0, 0.1, 2.5)))]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let priced = j.price(Usage { tier: 272_000, ..usage("openai/sol", DAY, &t) });
        assert_eq!(priced.cost_usd, Some(2.0));
        assert_eq!(priced.basis, CostBasis::Approximate);
    }

    #[test]
    fn a_mode_pays_its_own_rates() {
        let mut price = plain(rates(4.0, 20.0, 0.2, 5.0));
        price.modes.insert("fast".into(), rates(8.0, 40.0, 0.4, 10.0));
        let j = journal(vec![row("anthropic/opus", 0.0, price)]);
        let t = tokens(1_000_000.0, 1_000_000.0, 0.0, 0.0, 0.0);
        let priced = j.price(Usage { mode: "fast", ..usage("anthropic/opus", DAY, &t) });
        assert_eq!(priced.cost_usd, Some(48.0));
        assert_eq!(priced.basis, CostBasis::Estimated);
    }

    #[test]
    fn a_mode_the_price_does_not_carry_pays_base_rates_approximately() {
        let j = journal(vec![row("anthropic/opus", 0.0, plain(rates(4.0, 20.0, 0.2, 5.0)))]);
        let t = tokens(1_000_000.0, 0.0, 0.0, 0.0, 0.0);
        let priced = j.price(Usage { mode: "fast", ..usage("anthropic/opus", DAY, &t) });
        assert_eq!(priced.cost_usd, Some(4.0));
        assert_eq!(priced.basis, CostBasis::Approximate);
    }

    #[test]
    fn a_mode_past_a_tier_scales_the_tier_by_the_modes_factor() {
        let mut price = Price {
            rates: rates(2.0, 10.0, 0.1, 2.5),
            tiers: vec![Tier { over: 272_000, rates: rates(4.0, 15.0, 0.2, 5.0) }],
            modes: BTreeMap::new(),
        };
        price.modes.insert("fast".into(), rates(4.0, 20.0, 0.2, 5.0));
        let j = journal(vec![row("openai/sol", 0.0, price)]);
        let t = tokens(1_000_000.0, 1_000_000.0, 0.0, 0.0, 0.0);
        let priced = j.price(Usage { mode: "fast", tier: 272_000, ..usage("openai/sol", DAY, &t) });
        assert_eq!(priced.cost_usd, Some(8.0 + 30.0));
        assert_eq!(priced.basis, CostBasis::Estimated);
    }

    #[test]
    fn rows_arriving_out_of_order_are_sorted_by_time() {
        let j = journal(vec![
            row("anthropic/opus", 10.0 * DAY, plain(rates(4.0, 20.0, 0.2, 5.0))),
            row("anthropic/opus", 0.0, plain(rates(5.0, 25.0, 0.5, 6.25))),
        ]);
        assert_eq!(j.latest("anthropic/opus").map(|r| r.from), Some(10.0 * DAY));
    }
}

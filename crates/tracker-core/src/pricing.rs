//! API-equivalent cost calculation driven by an editable `pricing.json`.
//! Unknown models are never priced by guesswork: they are reported as unpriced.

use crate::model::Tokens;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The pricing file shipped with the app. A newer copy fetched from the app's repository takes its
/// place (see [`base`]), and the user's own prices sit on top of either.
pub const DEFAULT_PRICING_JSON: &str = include_str!("../../../config/pricing.json");

pub fn bundled() -> PricingFile {
    serde_json::from_str(DEFAULT_PRICING_JSON).expect("bundled pricing.json is valid")
}

/// A price list fetched from the app's repository, taken only when the app can price with it, it
/// still holds every model and alias the app shipped with and its date is a real day no later than
/// tomorrow, so a cut-short, broken or misdated copy changes nothing.
pub fn checked_list(s: &str) -> Result<PricingFile, PricingError> {
    let file: PricingFile = serde_json::from_str(s)?;
    if file.schema_version != 1 {
        return Err(PricingError::Schema(file.schema_version));
    }
    validate(&file)?;
    let tomorrow = chrono::Utc::now().date_naive() + chrono::Days::new(1);
    if file.day().is_none_or(|d| d > tomorrow) {
        return Err(PricingError::Invalid(format!("updated_at {} is not a day up to tomorrow", file.updated_at)));
    }
    let have: std::collections::HashSet<String> = file.models.iter().map(|m| m.id.to_ascii_lowercase()).collect();
    let shipped = bundled();
    if let Some(m) = shipped.models.iter().find(|m| !have.contains(&m.id.to_ascii_lowercase())) {
        return Err(PricingError::Invalid(format!("{} is missing", m.id)));
    }
    let names: std::collections::HashSet<String> = file.models.iter().flat_map(|m| std::iter::once(&m.id).chain(&m.aliases)).map(|n| n.to_ascii_lowercase()).collect();
    if let Some(a) = shipped.models.iter().flat_map(|m| &m.aliases).find(|a| !names.contains(&a.to_ascii_lowercase())) {
        return Err(PricingError::Invalid(format!("{a} is missing")));
    }
    if !file.user_aliases.is_empty() {
        return Err(PricingError::Invalid("a shared list has no user aliases".into()));
    }
    Ok(file)
}

/// The list the user's prices sit on: a fetched one from the bundled list's day or later, else the
/// bundled list.
pub fn base(fetched: Option<&str>) -> PricingFile {
    let bundled = bundled();
    match fetched.and_then(|s| checked_list(s).ok()) {
        Some(f) if f.day() >= bundled.day() => f,
        _ => bundled,
    }
}

fn day(s: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PricingFile {
    pub schema_version: u32,
    pub updated_at: String,
    #[serde(default = "usd")]
    pub currency: String,
    #[serde(default = "per_million")]
    pub unit: String,
    #[serde(default)]
    pub sources: HashMap<String, String>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub models: Vec<ModelPrice>,
    /// User-defined "price model X like model Y" mappings.
    #[serde(default)]
    pub user_aliases: HashMap<String, String>,
}

impl PricingFile {
    /// `updated_at` as a day; `None` when it is not one.
    pub fn day(&self) -> Option<chrono::NaiveDate> {
        day(&self.updated_at)
    }
}

fn usd() -> String {
    "USD".into()
}

fn per_million() -> String {
    "per_million_tokens".into()
}

/// USD per million tokens.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: Option<f64>,
    #[serde(default)]
    pub cache_write_5m: Option<f64>,
    #[serde(default)]
    pub cache_write_1h: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LongContext {
    pub threshold: u64,
    #[serde(flatten)]
    pub rates: Rates,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPrice {
    pub id: String,
    /// The vendor whose list price this is (`anthropic`, `deepseek`, `moonshotai`…).
    pub provider: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(flatten)]
    pub rates: Rates,
    #[serde(default)]
    pub long_context: Option<LongContext>,
    #[serde(default)]
    pub speed_multipliers: HashMap<String, f64>,
    #[serde(default)]
    pub geo_multipliers: HashMap<String, f64>,
    #[serde(default)]
    pub web_search_per_1k: Option<f64>,
    #[serde(default)]
    pub off_peak: Option<OffPeak>,
    /// Prices that take over from a day on (UTC), oldest first, e.g. when an introductory price
    /// ends; requests before it keep the prices above, so a price change never reprices the past.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub later: Vec<LaterRates>,
    #[serde(default)]
    pub verified_at: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Replaces the model's rates and its long-context tier; without `long_context` no tier applies
/// from that day. `speed_multipliers` changes only the speeds it names, until a later entry names
/// them again.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LaterRates {
    pub from: chrono::NaiveDate,
    #[serde(flatten)]
    pub rates: Rates,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long_context: Option<LongContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_multipliers: Option<HashMap<String, f64>>,
}

impl ModelPrice {
    /// The dated entries begun by a request's day, newest first. A request without a time takes
    /// today's.
    fn dated(&self, c: &CostInput) -> impl Iterator<Item = &LaterRates> + use<'_> {
        self.begun_by(c.ts_ms.unwrap_or_else(|| chrono::Utc::now().timestamp_millis()))
    }

    fn begun_by(&self, ms: i64) -> impl Iterator<Item = &LaterRates> + use<'_> {
        let day = chrono::DateTime::from_timestamp_millis(ms).map(|t| t.date_naive());
        self.later.iter().rev().filter(move |l| day.is_some_and(|d| l.from <= d))
    }

    /// This model with the rates, long-context tier and speed multipliers in force at `ms` in place
    /// of its first ones, as the settings show it; the dated entries stay.
    pub fn in_force(&self, ms: i64) -> ModelPrice {
        let begun: Vec<&LaterRates> = self.begun_by(ms).collect();
        let Some(&latest) = begun.first() else {
            return self.clone();
        };
        let mut speed_multipliers = self.speed_multipliers.clone();
        // apply from oldest to newest so each dated entry overrides only the speeds it names
        for l in begun.into_iter().rev() {
            if let Some(sm) = &l.speed_multipliers {
                for (k, v) in sm {
                    speed_multipliers.insert(k.clone(), *v);
                }
            }
        }
        ModelPrice {
            rates: latest.rates.clone(),
            long_context: latest.long_context.clone(),
            speed_multipliers,
            ..self.clone()
        }
    }

    /// Every `(rates, long_context, speed_multipliers)` state this entry takes across time: its
    /// initial state followed by each dated `later` entry's effective state.
    fn states(&self) -> Vec<(&Rates, Option<&LongContext>, HashMap<String, f64>)> {
        let mut speeds = self.speed_multipliers.clone();
        let mut out = Vec::with_capacity(1 + self.later.len());
        out.push((&self.rates, self.long_context.as_ref(), speeds.clone()));
        for l in &self.later {
            if let Some(sm) = &l.speed_multipliers {
                for (k, v) in sm {
                    speeds.insert(k.clone(), *v);
                }
            }
            out.push((&l.rates, l.long_context.as_ref(), speeds.clone()));
        }
        out
    }

    /// Whether `m` matches every user-editable pricing field of this entry as listed for any of its
    /// days: a model shown as it was in force and saved unchanged is no edit.
    fn lists(&self, m: &ModelPrice) -> bool {
        if m.web_search_per_1k != self.web_search_per_1k
            || m.geo_multipliers != self.geo_multipliers
            || m.off_peak != self.off_peak
        {
            return false;
        }
        self.states().iter().any(|(r, lc, sm)| m.rates == **r && m.long_context.as_ref() == *lc && m.speed_multipliers == *sm)
    }

    fn lists_rates(&self, rates: &Rates) -> bool {
        self.rates == *rates || self.later.iter().any(|l| l.rates == *rates)
    }

    fn lists_long_context(&self, lc: &Option<LongContext>) -> bool {
        self.long_context == *lc || self.later.iter().any(|l| l.long_context == *lc)
    }

    fn lists_speeds(&self, speeds: &HashMap<String, f64>) -> bool {
        self.states().iter().any(|(_, _, sm)| sm == speeds)
    }

    /// The rates and long-context tier in force on a request's day.
    fn prices_on(&self, c: &CostInput) -> (&Rates, Option<&LongContext>) {
        match self.dated(c).next() {
            Some(l) => (&l.rates, l.long_context.as_ref()),
            None => (&self.rates, self.long_context.as_ref()),
        }
    }

    /// The multiplier of a speed on a request's day: the newest dated entry naming it, else the
    /// model's own.
    fn speed_on(&self, speed: &str, c: &CostInput) -> Option<f64> {
        self.dated(c).find_map(|l| l.speed_multipliers.as_ref()?.get(speed)).or_else(|| self.speed_multipliers.get(speed)).copied()
    }

    /// The long-context tier when this request's prompt is over its threshold.
    fn long_tier(&self, c: &CostInput) -> Option<&LongContext> {
        self.prices_on(c).1.filter(|lc| c.request_input > lc.threshold)
    }

    fn rates_for(&self, c: &CostInput) -> &Rates {
        let (rates, lc) = self.prices_on(c);
        lc.filter(|lc| c.request_input > lc.threshold).map_or(rates, |lc| &lc.rates)
    }
}

/// A lower price outside the vendor's busy hours (DeepSeek halves it).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OffPeak {
    /// Multiplies every token category outside the busy hours.
    pub multiplier: f64,
    /// The busy hours, `[start, end)` in UTC, Monday to Friday; weekends are off-peak.
    pub peak_hours_utc: Vec<[u8; 2]>,
}

impl OffPeak {
    fn applies(&self, ts_ms: i64) -> bool {
        use chrono::{Datelike, Timelike, Weekday};
        let Some(t) = chrono::DateTime::from_timestamp_millis(ts_ms) else { return false };
        if matches!(t.weekday(), Weekday::Sat | Weekday::Sun) {
            return true;
        }
        let h = t.hour() as u8;
        !self.peak_hours_utc.iter().any(|[start, end]| (*start..*end).contains(&h))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Cost {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub web_search: f64,
}

impl Cost {
    pub fn total(&self) -> f64 {
        self.input + self.output + self.cache_read + self.cache_write + self.web_search
    }
    pub fn add(&mut self, o: &Cost) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.web_search += o.web_search;
    }
}

#[derive(Clone, Copy)]
pub struct CostInput<'a> {
    pub model: &'a str,
    pub tokens: &'a Tokens,
    pub request_input: u64,
    pub web_search_requests: u32,
    pub speed: Option<&'a str>,
    pub inference_geo: Option<&'a str>,
    /// When the request was made; `None` prices it at the list (busy-hours) rate.
    pub ts_ms: Option<i64>,
}

#[derive(Debug, thiserror::Error)]
pub enum PricingError {
    #[error("invalid pricing file: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("unsupported pricing schema version {0}")]
    Schema(u32),
    #[error("invalid pricing entry: {0}")]
    Invalid(String),
}

/// Far above any real price per million tokens or multiplier, and low enough that a cost of a
/// billion tokens stays a finite number.
const MAX_RATE: f64 = 1_000_000.0;

fn check_rate(what: &str, v: f64) -> Result<(), PricingError> {
    if v.is_finite() && (0.0..=MAX_RATE).contains(&v) {
        Ok(())
    } else {
        Err(PricingError::Invalid(format!("{what} must be a number from 0 to {MAX_RATE}, got {v}")))
    }
}

fn check_rates(id: &str, r: &Rates) -> Result<(), PricingError> {
    check_rate(&format!("{id}.input"), r.input)?;
    check_rate(&format!("{id}.output"), r.output)?;
    for (name, v) in [("cache_read", r.cache_read), ("cache_write_5m", r.cache_write_5m), ("cache_write_1h", r.cache_write_1h)] {
        if let Some(v) = v {
            check_rate(&format!("{id}.{name}"), v)?;
        }
    }
    Ok(())
}

/// Costs are computed in USD per million tokens, so any other unit or currency is refused.
fn validate(file: &PricingFile) -> Result<(), PricingError> {
    if file.currency != "USD" {
        return Err(PricingError::Invalid(format!("currency must be USD, got {}", file.currency)));
    }
    if file.unit != "per_million_tokens" {
        return Err(PricingError::Invalid(format!("unit must be per_million_tokens, got {}", file.unit)));
    }
    let mut names = std::collections::HashSet::new();
    for m in &file.models {
        let id = m.id.trim();
        if id.is_empty() {
            return Err(PricingError::Invalid("model with an empty id".into()));
        }
        for name in std::iter::once(&m.id).chain(&m.aliases) {
            if !names.insert(name.to_ascii_lowercase()) {
                return Err(PricingError::Invalid(format!("{name} names more than one model")));
            }
        }
        check_rates(id, &m.rates)?;
        if let Some(lc) = &m.long_context {
            check_rates(&format!("{id}.long_context"), &lc.rates)?;
        }
        for (k, v) in m.speed_multipliers.iter().chain(&m.geo_multipliers) {
            check_rate(&format!("{id} multiplier {k}"), *v)?;
        }
        if let Some(v) = m.web_search_per_1k {
            check_rate(&format!("{id}.web_search_per_1k"), v)?;
        }
        for (i, l) in m.later.iter().enumerate() {
            check_rates(&format!("{id}.later[{i}]"), &l.rates)?;
            match (&l.long_context, &m.long_context) {
                (Some(lc), _) => check_rates(&format!("{id}.later[{i}].long_context"), &lc.rates)?,
                // left out it would be read as "no tier any more": it has to be stated
                (None, Some(_)) => return Err(PricingError::Invalid(format!("{id}.later[{i}] needs the long-context tier the model has"))),
                (None, None) => {}
            }
            for (k, v) in l.speed_multipliers.iter().flatten() {
                check_rate(&format!("{id}.later[{i}] multiplier {k}"), *v)?;
            }
            if i > 0 && m.later[i - 1].from >= l.from {
                return Err(PricingError::Invalid(format!("{id}.later must be in date order")));
            }
        }
        if let Some(op) = &m.off_peak {
            check_rate(&format!("{id}.off_peak.multiplier"), op.multiplier)?;
            if op.peak_hours_utc.iter().any(|[start, end]| start >= end || *end > 24) {
                return Err(PricingError::Invalid(format!("{id}.off_peak hours must be [start, end) within 0..24")));
            }
        }
    }
    for (alias, target) in &file.user_aliases {
        if !names.contains(&target.to_ascii_lowercase()) {
            return Err(PricingError::Invalid(format!("user alias {alias} points to unknown model {target}")));
        }
    }
    Ok(())
}

pub struct PriceBook {
    file: PricingFile,
    index: HashMap<String, usize>,
    /// Prices from OpenCode's model catalog, for models the price list does not know.
    catalog: HashMap<String, ModelPrice>,
}

/// Vendors whose own catalog entry is their international list price. Resellers are left out
/// (their price is not the model's), and so are the China sites, which list some prices in CNY.
const CATALOG_VENDORS: [&str; 13] = ["anthropic", "openai", "google", "deepseek", "moonshotai", "zai", "xai", "mistral", "minimax", "alibaba", "cohere", "perplexity", "inception"];

/// Prices from OpenCode's local model catalog (`models.json`, a models.dev snapshot), keyed by
/// lowercase model id. Nothing here was checked against a pricing page: the app marks them.
pub fn catalog_prices(json: &str) -> HashMap<String, ModelPrice> {
    let mut out = HashMap::new();
    let Ok(serde_json::Value::Object(all)) = serde_json::from_str::<serde_json::Value>(json) else { return out };
    // the same bounds as the shipped list, so a catalog entry cannot make a cost infinite either
    let num = |v: &serde_json::Value, k: &str| v.get(k).and_then(serde_json::Value::as_f64).filter(|x| (0.0..=MAX_RATE).contains(x));
    let rates = |c: &serde_json::Value| -> Option<Rates> {
        Some(Rates { input: num(c, "input")?, output: num(c, "output")?, cache_read: num(c, "cache_read"), cache_write_5m: num(c, "cache_write"), cache_write_1h: None })
    };
    for vendor in CATALOG_VENDORS {
        let Some(models) = all.get(vendor).and_then(|p| p.get("models")).and_then(serde_json::Value::as_object) else { continue };
        for (key, m) in models {
            let Some(cost) = m.get("cost") else { continue };
            // a free or subscription-only entry has no price to show
            let Some(r) = rates(cost).filter(|r| r.input > 0.0 || r.output > 0.0) else { continue };
            let id = m.get("id").and_then(serde_json::Value::as_str).unwrap_or(key);
            let id = id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase();
            let long_context = cost.get("context_over_200k").and_then(rates).map(|rates| LongContext { threshold: 200_000, rates });
            out.entry(id.clone()).or_insert(ModelPrice {
                id,
                provider: vendor.into(),
                aliases: Vec::new(),
                rates: r,
                long_context,
                speed_multipliers: HashMap::new(),
                geo_multipliers: HashMap::new(),
                web_search_per_1k: None,
                off_peak: None,
                later: Vec::new(),
                verified_at: None,
                notes: Some("OpenCode model catalog".into()),
            });
        }
    }
    out
}

/// Cache-read prices the bundled list once had wrong, with the day of the first list that fixed
/// them. A full list saved before the fix holds the old value, which the user never typed.
const FIXED_CACHE_READS: [(&str, f64, &str); 1] = [("claude-sonnet-5-5", 0.2, "2026-10-10")];

/// What a saved price list needs to keep: the models whose user-editable pricing fields differ from
/// every day `base` lists for them and the models it does not have. The rest follows `base` on
/// every load.
pub fn user_changes(mut file: PricingFile, base: &PricingFile) -> PricingFile {
    file.models.retain(|m| base.models.iter().find(|b| b.id.eq_ignore_ascii_case(&m.id)).is_none_or(|b| !b.lists(m)));
    file
}

/// The list as the settings show it: each model at the rates in force at `ms`.
pub fn shown_on(file: &PricingFile, ms: i64) -> PricingFile {
    PricingFile { models: file.models.iter().map(|m| m.in_force(ms)).collect(), ..file.clone() }
}

impl PriceBook {
    pub fn default_book() -> PriceBook {
        PriceBook::from_json(DEFAULT_PRICING_JSON).expect("bundled pricing.json is valid")
    }

    pub fn from_json(s: &str) -> Result<PriceBook, PricingError> {
        PriceBook::from_file(serde_json::from_str(s)?)
    }

    pub fn from_file(file: PricingFile) -> Result<PriceBook, PricingError> {
        if file.schema_version != 1 {
            return Err(PricingError::Schema(file.schema_version));
        }
        validate(&file)?;
        let mut index = HashMap::new();
        for (i, m) in file.models.iter().enumerate() {
            index.insert(m.id.to_ascii_lowercase(), i);
            for a in &m.aliases {
                index.insert(a.to_ascii_lowercase(), i);
            }
        }
        Ok(PriceBook { file, index, catalog: HashMap::new() })
    }

    /// A saved price list keeps its edits but still learns models and aliases added to `base`
    /// after it was saved; a name it already uses keeps its meaning. A saved model whose rates the
    /// user never changed (any of the rates `base` lists for it) takes the `base` entry, so later
    /// corrections and dated price changes reach it. An edited model keeps the user's price on every day; of the dated changes only the
    /// list's speed multipliers reach it, since the settings edit rates, not speeds.
    pub fn from_user_json(s: &str, base: &PricingFile) -> Result<PriceBook, PricingError> {
        let mut file: PricingFile = serde_json::from_str(s)?;
        let saved_on = file.day();
        let known = |f: &PricingFile| -> std::collections::HashSet<String> {
            f.models.iter().flat_map(|m| std::iter::once(&m.id).chain(&m.aliases)).chain(f.user_aliases.keys()).map(|n| n.to_ascii_lowercase()).collect()
        };
        for b in base.models.iter().cloned() {
            let mut names = known(&file);
            if let Some(m) = file.models.iter_mut().find(|m| m.id.eq_ignore_ascii_case(&b.id)) {
                let shipped_wrong = FIXED_CACHE_READS.iter().any(|(id, wrong, fixed_on)| m.id.eq_ignore_ascii_case(id) && m.rates.cache_read == Some(*wrong) && saved_on.is_some_and(|d| Some(d) < day(fixed_on)));
                if shipped_wrong {
                    m.rates.cache_read = b.rates.cache_read;
                }
                if b.lists(m) {
                    let aliases = std::mem::take(&mut m.aliases);
                    *m = ModelPrice { aliases, ..b.clone() };
                } else {
                    let rates_edited = !b.lists_rates(&m.rates);
                    let lc_edited = !b.lists_long_context(&m.long_context);
                    let speeds_edited = !rates_edited && !b.lists_speeds(&m.speed_multipliers);
                    if rates_edited {
                        let (rates, long_context) = (m.rates.clone(), m.long_context.clone());
                        m.later = b
                            .later
                            .iter()
                            .filter(|l| l.speed_multipliers.is_some())
                            .map(|l| LaterRates { from: l.from, rates: rates.clone(), long_context: long_context.clone(), speed_multipliers: l.speed_multipliers.clone() })
                            .collect();
                        // the settings edit rates only: the speeds stay the list's, as it changes them
                        m.speed_multipliers.clone_from(&b.speed_multipliers);
                    } else {
                        m.rates = b.rates.clone();
                        if !lc_edited {
                            m.long_context = b.long_context.clone();
                        }
                        if !speeds_edited {
                            m.speed_multipliers.clone_from(&b.speed_multipliers);
                        }
                        m.later = b
                            .later
                            .iter()
                            .map(|l| LaterRates {
                                from: l.from,
                                rates: l.rates.clone(),
                                long_context: if lc_edited { m.long_context.clone() } else { l.long_context.clone() },
                                speed_multipliers: if speeds_edited { None } else { l.speed_multipliers.clone() },
                            })
                            .collect();
                    }
                }
                for a in b.aliases {
                    if names.insert(a.to_ascii_lowercase()) {
                        m.aliases.push(a);
                    }
                }
            } else if !names.contains(&b.id.to_ascii_lowercase()) {
                let mut b = b;
                b.aliases.retain(|a| names.insert(a.to_ascii_lowercase()));
                file.models.push(b);
            }
        }
        // the list's own date, so the settings say how current the prices underneath are
        file.updated_at.clone_from(&base.updated_at);
        PriceBook::from_file(file)
    }

    pub fn file(&self) -> &PricingFile {
        &self.file
    }

    pub fn with_catalog(mut self, catalog: HashMap<String, ModelPrice>) -> PriceBook {
        self.catalog = catalog;
        self
    }

    fn listed(&self, model: &str) -> Option<&ModelPrice> {
        let m = model.trim().to_ascii_lowercase();
        let find = |k: &str| self.index.get(k).map(|&i| &self.file.models[i]);
        let named = |k: &str| {
            find(k).or_else(|| {
                self.file
                    .user_aliases
                    .iter()
                    .find(|(a, _)| a.eq_ignore_ascii_case(k))
                    .and_then(|(_, target)| find(&target.to_ascii_lowercase()))
            })
        };
        // a dated id takes the price of its base, user aliases included; one suffix only
        named(&m).or_else(|| strip_date_suffix(&m).and_then(named))
    }

    fn cataloged(&self, model: &str) -> Option<&ModelPrice> {
        let m = model.trim().to_ascii_lowercase();
        self.catalog.get(&m).or_else(|| strip_date_suffix(&m).and_then(|b| self.catalog.get(b)))
    }

    /// Priced only by OpenCode's catalog, not by the price list.
    pub fn from_catalog(&self, model: &str) -> bool {
        self.listed(model).is_none() && self.cataloged(model).is_some()
    }

    /// The catalog prices of `models` the price list does not know.
    pub fn catalog_entries<'a>(&self, models: impl IntoIterator<Item = &'a str>) -> Vec<ModelPrice> {
        models.into_iter().filter(|m| self.from_catalog(m)).filter_map(|m| self.cataloged(m).cloned()).collect()
    }

    /// Exact id → alias → user alias → id without a `-YYYYMMDD` or `-YYYY-MM-DD` date suffix, then OpenCode's
    /// catalog. Nothing fuzzier, so a new model is reported as unpriced instead of silently
    /// getting a wrong price.
    pub fn lookup(&self, model: &str) -> Option<&ModelPrice> {
        self.listed(model).or_else(|| self.cataloged(model))
    }

    /// `None` when the model has no known price.
    pub fn cost(&self, c: &CostInput) -> Option<Cost> {
        let p = self.lookup(c.model)?;
        let rates = p.rates_for(c);
        let mult = multiplier(p, c);
        let per = |tokens: u64, rate: f64| tokens as f64 * rate / 1_000_000.0 * mult;
        let cw5_rate = rates.cache_write_5m.unwrap_or(rates.input);
        let cw1_rate = rates.cache_write_1h.unwrap_or(cw5_rate);
        let t = c.tokens;
        let cw_1h = t.cache_write_1h.min(t.cache_write);
        Some(Cost {
            input: per(t.input, rates.input),
            output: per(t.output, rates.output),
            cache_read: per(t.cache_read, rates.cache_read.unwrap_or(rates.input)),
            cache_write: per(t.cache_write - cw_1h, cw5_rate) + per(cw_1h, cw1_rate),
            web_search: p.web_search_per_1k.map(|r| c.web_search_requests as f64 * r / 1000.0).unwrap_or(0.0),
        })
    }
}

/// Speed, region and time of day, which scale every token category alike.
fn multiplier(p: &ModelPrice, c: &CostInput) -> f64 {
    let off_peak = match (&p.off_peak, c.ts_ms) {
        (Some(op), Some(ts)) if op.applies(ts) => op.multiplier,
        _ => 1.0,
    };
    c.speed.and_then(|s| p.speed_on(s, c)).unwrap_or(1.0) * c.inference_geo.and_then(|g| p.geo_multipliers.get(g)).copied().unwrap_or(1.0) * off_peak
}

impl PriceBook {
    /// Net API-equivalent saving from prompt caching for one request: cache reads billed below
    /// the input price, minus the premium paid for cache writes. Negative when writes were
    /// never re-used enough to pay off. `None` for unpriced models.
    pub fn cache_savings(&self, c: &CostInput) -> Option<f64> {
        let p = self.lookup(c.model)?;
        let rates = p.rates_for(c);
        let mult = multiplier(p, c);
        let per = |tokens: u64, rate: f64| tokens as f64 * rate / 1_000_000.0 * mult;
        let read_rate = rates.cache_read.unwrap_or(rates.input);
        let cw5 = rates.cache_write_5m.unwrap_or(rates.input);
        let cw1 = rates.cache_write_1h.unwrap_or(cw5);
        let t = c.tokens;
        let w1h = t.cache_write_1h.min(t.cache_write);
        let saved = per(t.cache_read, rates.input - read_rate);
        let premium = per(t.cache_write - w1h, cw5 - rates.input) + per(w1h, cw1 - rates.input);
        Some(saved - premium)
    }
}

impl PriceBook {
    pub fn is_long_context(&self, c: &CostInput) -> bool {
        self.lookup(c.model).and_then(|p| p.long_tier(c)).is_some()
    }

    /// What the long-context tier added to this request over the model's standard rates
    /// (0 below the threshold; `None` for unpriced models).
    pub fn long_context_premium(&self, c: &CostInput) -> Option<f64> {
        let p = self.lookup(c.model)?;
        let Some(threshold) = p.long_tier(c).map(|lc| lc.threshold) else { return Some(0.0) };
        let with_tier = self.cost(c)?.total();
        // the same request just under the threshold uses the standard rates
        let standard = self.cost(&CostInput { request_input: threshold, ..*c })?.total();
        Some(with_tier - standard)
    }
}

/// `-YYYYMMDD` or `-YYYY-MM-DD`.
fn strip_date_suffix(m: &str) -> Option<&str> {
    let (head, tail) = m.rsplit_once('-')?;
    if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_digit()) {
        return Some(head);
    }
    let cut = m.len().checked_sub(11)?;
    let (head, tail) = (m.get(..cut)?, m.get(cut..)?.as_bytes());
    let dashes = [0, 5, 8];
    (tail.iter().enumerate().all(|(i, b)| if dashes.contains(&i) { *b == b'-' } else { b.is_ascii_digit() }) && !head.is_empty()).then_some(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(input: u64, cr: u64, cw: u64, cw1h: u64, out: u64) -> Tokens {
        Tokens { input, cache_read: cr, cache_write: cw, cache_write_1h: cw1h, output: out, reasoning: 0 }
    }

    fn cost(book: &PriceBook, model: &str, t: &Tokens, req: u64, speed: Option<&str>, geo: Option<&str>) -> Option<f64> {
        book.cost(&CostInput { model, tokens: t, request_input: req, web_search_requests: 0, speed, inference_geo: geo, ts_ms: None })
            .map(|c| (c.total() * 1e6).round() / 1e6)
    }

    #[test]
    fn bundled_file_parses_and_every_model_has_a_verification_date() {
        let b = PriceBook::default_book();
        assert!(b.file().models.len() > 10);
        assert!(b.file().models.iter().all(|m| m.verified_at.is_some() && m.rates.input > 0.0 && m.rates.output > 0.0));
    }

    #[test]
    fn anthropic_cache_ttl_tiers_are_priced_separately() {
        let b = PriceBook::default_book();
        // opus 5.5 & 5.6: 1M input $4, 1M 5m-write $5, 1M 1h-write $8, 1M read $0.20, 1M output $20
        let t = tokens(1_000_000, 1_000_000, 2_000_000, 1_000_000, 1_000_000);
        assert_eq!(cost(&b, "claude-opus-5-5", &t, 0, None, None), Some(4.0 + 0.2 + 5.0 + 8.0 + 20.0));
        assert_eq!(cost(&b, "claude-opus-5-6", &t, 0, None, None), Some(4.0 + 0.2 + 5.0 + 8.0 + 20.0));
        // sonnet 5.6: 1M input $2, 1M 5m-write $2.5, 1M 1h-write $4, 1M read $0.10, 1M output $10
        assert_eq!(cost(&b, "claude-sonnet-5-6", &t, 0, None, None), Some(2.0 + 0.1 + 2.5 + 4.0 + 10.0));
    }

    #[test]
    fn fast_mode_and_us_residency_multiply() {
        let b = PriceBook::default_book();
        let t = tokens(1_000_000, 0, 0, 0, 0);
        assert_eq!(cost(&b, "claude-opus-5-5", &t, 0, Some("fast"), None), Some(8.0));
        assert_eq!(cost(&b, "claude-opus-5-5", &t, 0, Some("standard"), Some("us")), Some(4.4));
        assert_eq!(cost(&b, "claude-opus-5-5", &t, 0, None, Some("not_available")), Some(4.0));
        assert_eq!(cost(&b, "claude-opus-5-6", &t, 0, Some("fast"), None), Some(8.0));
        assert_eq!(cost(&b, "claude-opus-5-6", &t, 0, Some("standard"), Some("us")), Some(4.4));
        assert_eq!(cost(&b, "claude-sonnet-5-6", &t, 0, Some("standard"), Some("us")), Some(2.2));
    }

    #[test]
    fn openai_long_context_tier_is_chosen_per_request() {
        let b = PriceBook::default_book();
        let t = tokens(1_000_000, 0, 0, 0, 0);
        assert_eq!(cost(&b, "gpt-5.6-sol", &t, 272_000, None, None), Some(4.0));
        assert_eq!(cost(&b, "gpt-5.6-sol", &t, 272_001, None, None), Some(8.0));
    }

    #[test]
    fn claude_haiku_5_5_is_priced_by_prompt_length_and_sonnet_5_5_cache_reads_are_cheaper() {
        let b = PriceBook::default_book();
        let input = tokens(1_000_000, 0, 0, 0, 0);
        assert_eq!(cost(&b, "claude-haiku-5-5", &input, 100_000, None, None), Some(0.1));
        assert_eq!(cost(&b, "claude-haiku-5-5", &input, 100_001, None, None), Some(0.5));
        let reads = tokens(0, 1_000_000, 0, 0, 0);
        assert_eq!(cost(&b, "claude-haiku-5-5", &reads, 150_000, None, None), Some(0.05));
        assert_eq!(cost(&b, "claude-sonnet-5-5", &reads, 0, None, None), Some(0.1));
    }

    #[test]
    fn missing_cache_write_rate_falls_back_to_input() {
        let b = PriceBook::default_book();
        let t = tokens(0, 0, 1_000_000, 0, 0);
        assert_eq!(cost(&b, "gpt-5.5", &t, 0, None, None), Some(5.0));
    }

    #[test]
    fn dated_ids_and_aliases_resolve_but_unknown_models_do_not() {
        let b = PriceBook::default_book();
        assert_eq!(b.lookup("claude-haiku-4-5-20251001").unwrap().id, "claude-haiku-4-5");
        assert_eq!(b.lookup("claude-sonnet-4-5-20250929").unwrap().id, "claude-sonnet-4-5");
        assert_eq!(b.lookup("claude-3-7-sonnet-20250219").unwrap().id, "claude-3-7-sonnet");
        assert_eq!(b.lookup("claude-3-5-sonnet-20240620").unwrap().id, "claude-3-5-sonnet");
        assert_eq!(b.lookup("claude-3-5-sonnet-latest").unwrap().id, "claude-3-5-sonnet");
        assert_eq!(b.lookup("CLAUDE-OPUS-5").unwrap().id, "claude-opus-5");
        assert_eq!(b.lookup("qwen3.8-max-2026-09-14").unwrap().id, "qwen3.8-max");
        assert!(b.lookup("-2026-09-14").is_none());
        assert!(b.lookup("codex-auto-review").is_none());
        assert!(b.lookup("claude-opus-5-5-preview").is_none()); // no fuzzy matching
        assert!(b.lookup("gpt-5.6").is_none());
        assert!(b.lookup("claude-opus-5-20260101-20260101").is_none(), "one date suffix only");
        let long = format!("claude-opus-5{}", "-20260101".repeat(8000));
        assert!(b.lookup(&long).is_none());
    }

    #[test]
    fn antigravity_served_ids_resolve_to_the_model_shown_in_antigravity() {
        let b = PriceBook::default_book();
        for (served, id) in [
            ("gemini-3-flash-a", "gemini-3.5-flash"),
            ("gemini-3-flash-b", "gemini-3.5-flash"),
            ("gemini-3-flash-c", "gemini-3.5-flash"),
            ("gemini-3.8-flash-n", "gemini-3.8-flash"),
            ("gemini-3.8-flash-tiered", "gemini-3.8-flash"),
            ("gemini-3.7-flash-high", "gemini-3.7-flash"),
            ("gemini-3.6-flash-medium", "gemini-3.6-flash"),
            ("gemini-3.1-pro-low", "gemini-3.1-pro-preview"),
            ("gemini-4-neon-low", "gemini-4-neon"),
            ("gemini-4-neon-high", "gemini-4-neon"),
            ("gemini-4-neon-xhigh", "gemini-4-neon"),
            ("gemini-neon-xhigh", "gemini-4-neon"),
            ("gemini-4-carbon-high", "gemini-4-carbon"),
            ("gemini-4-argon-xhigh", "gemini-4-argon"),
            ("gemini-4-hydrogen-medium", "gemini-4-hydrogen"),
            ("gemini-4-hydrogen-tiered-high", "gemini-4-hydrogen"),
            ("gemini-4-hydrogen-tiered-xhigh", "gemini-4-hydrogen"),
            ("claude-opus-4-6-thinking", "claude-opus-4-6"),
            ("claude-sonnet-5-6-thinking", "claude-sonnet-5-6"),
            ("claude-sonnet-5-6-high", "claude-sonnet-5-6"),
            ("claude-sonnet-5-6-xhigh", "claude-sonnet-5-6"),
            ("claude-opus-5-6-low", "claude-opus-5-6"),
            ("claude-opus-5-6-xhigh", "claude-opus-5-6"),
            ("claude-sonnet-5-5-thinking", "claude-sonnet-5-5"),
            ("claude-sonnet-5-5-high", "claude-sonnet-5-5"),
            ("claude-sonnet-5-5-xhigh", "claude-sonnet-5-5"),
            ("claude-opus-5-5-low", "claude-opus-5-5"),
            ("claude-opus-5-5-xhigh", "claude-opus-5-5"),
            ("gpt-oss-120b-maas", "gpt-oss-120b"),
            ("gpt-oss-120b-medium", "gpt-oss-120b"),
        ] {
            assert_eq!(b.lookup(served).map(|m| m.id.as_str()), Some(id), "{served}");
        }
    }

    #[test]
    fn older_openai_models_that_codex_still_uses_are_priced() {
        let b = PriceBook::default_book();
        for id in ["gpt-5.4", "gpt-5.4-mini", "gpt-5.4-nano", "gpt-5.2", "gpt-5.1", "gpt-5", "gpt-5-mini", "gpt-5-nano"] {
            assert_eq!(b.lookup(id).map(|m| m.id.as_str()), Some(id));
        }
        for id in ["gpt-5.2-codex", "gpt-5.1-codex-max", "gpt-5.1-codex", "gpt-5.1-codex-mini", "gpt-5-codex"] {
            assert_eq!(b.lookup(id).map(|m| m.id.as_str()), Some(id), "older Codex models in old logs");
        }
        assert_eq!(b.lookup("gpt-5.4").unwrap().long_context.as_ref().map(|l| l.threshold), Some(272_000));
    }

    #[test]
    fn a_saved_price_list_keeps_its_edits_and_learns_newer_models() {
        let mut f: PricingFile = serde_json::from_str(DEFAULT_PRICING_JSON).unwrap();
        // saved by an older version: no Gemini 3.8 Flash, no -high alias, one edited price
        f.models.retain(|m| m.id != "gemini-3.8-flash");
        let sonnet = f.models.iter_mut().find(|m| m.id == "claude-sonnet-5-5").unwrap();
        sonnet.aliases.retain(|a| a.ends_with("-thinking"));
        sonnet.rates.input = 9.0;
        f.user_aliases.insert("gemini-3.8-flash-high".into(), "gemini-3.5-flash".into());
        let b = PriceBook::from_user_json(&serde_json::to_string(&f).unwrap(), &bundled()).unwrap();

        assert_eq!(b.lookup("gemini-3.8-flash").map(|m| m.id.as_str()), Some("gemini-3.8-flash"));
        let s = b.lookup("claude-sonnet-5-5-high").unwrap();
        assert_eq!((s.id.as_str(), s.rates.input), ("claude-sonnet-5-5", 9.0), "the edit stays");
        assert_eq!(b.lookup("gemini-3.8-flash-high").map(|m| m.id.as_str()), Some("gemini-3.5-flash"), "a user alias wins");
        assert_eq!(b.file().models.iter().filter(|m| m.id == "gemini-3.8-flash").count(), 1);
    }

    #[test]
    fn user_alias_prices_an_unknown_model_like_a_known_one() {
        let mut f: PricingFile = serde_json::from_str(DEFAULT_PRICING_JSON).unwrap();
        f.user_aliases.insert("codex-auto-review".into(), "gpt-5.6-terra".into());
        let b = PriceBook::from_json(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(b.lookup("codex-auto-review").unwrap().id, "gpt-5.6-terra");
        assert_eq!(b.lookup("codex-auto-review-20261001").unwrap().id, "gpt-5.6-terra", "a dated id follows the alias too");
    }

    #[test]
    fn opencode_vendors_are_priced_under_the_names_opencode_logs() {
        let b = PriceBook::default_book();
        let t = tokens(1_000_000, 1_000_000, 0, 0, 1_000_000);
        // a retired DeepSeek name is billed as its successor, at the peak price
        assert_eq!(cost(&b, "deepseek-v4-flash", &t, 0, None, None), Some(0.30 + 0.006 + 1.20));
        // Fireworks' and Bedrock's spellings of GLM
        assert_eq!(cost(&b, "glm-5p1", &t, 0, None, None), cost(&b, "glm-5.1", &t, 0, None, None));
        assert_eq!(cost(&b, "zai.glm-4.7", &t, 0, None, None), Some(0.6 + 0.11 + 2.2));
        assert_eq!(cost(&b, "glm4.7", &t, 0, None, None), cost(&b, "zai.glm-4.7", &t, 0, None, None), "NVIDIA's spelling");
        // xAI doubles a request whose prompt reaches 200k; a retired Grok costs Grok 4.3
        assert_eq!(cost(&b, "grok-4.7", &t, 250_000, None, None), Some(4.0 + 1.0 + 12.0));
        assert_eq!(cost(&b, "grok-code-fast-1", &t, 0, None, None), Some(1.25 + 0.2 + 2.5));
        // Qwen's cache reads at the documented 20 %, and its first input tier
        assert_eq!(cost(&b, "qwen3-coder-flash", &t, 40_000, None, None), Some(0.5 + 0.1 + 2.5));
        assert_eq!(b.lookup("MiniMax-M3").map(|m| m.provider.as_str()), Some("minimax"));
    }

    #[test]
    fn deepseek_is_half_price_outside_its_busy_hours() {
        let b = PriceBook::default_book();
        let t = tokens(1_000_000, 1_000_000, 0, 0, 1_000_000);
        let at = |ts: Option<i64>| {
            b.cost(&CostInput { model: "deepseek-v4-pro", tokens: &t, request_input: 0, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: ts })
                .map(|c| (c.total() * 1e6).round() / 1e6)
        };
        let utc = |d: u32, h: u32, m: u32| chrono::NaiveDate::from_ymd_opt(2026, 10, d).unwrap().and_hms_opt(h, m, 0).unwrap().and_utc().timestamp_millis();
        let full = Some(5.324); // 1.32 + 0.044 + 3.96
        let half = Some(2.662);
        assert_eq!(at(None), full, "no time: the list price");
        // Monday 2026-10-26
        assert_eq!(at(Some(utc(26, 1, 0))), full);
        assert_eq!(at(Some(utc(26, 3, 59))), full);
        assert_eq!(at(Some(utc(26, 4, 0))), half, "the busy hours end at 04:00");
        assert_eq!(at(Some(utc(26, 9, 30))), full);
        assert_eq!(at(Some(utc(26, 22, 0))), half);
        // Saturday 2026-10-24, inside the weekday busy hours
        assert_eq!(at(Some(utc(24, 7, 0))), half);
        // other models do not change with the time
        let claude = |ts| b.cost(&CostInput { model: "claude-sonnet-5", tokens: &t, request_input: 0, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: ts }).map(|c| c.total());
        assert_eq!(claude(Some(utc(24, 7, 0))), claude(None));
    }

    fn catalog() -> HashMap<String, ModelPrice> {
        catalog_prices(
            r#"{
              "deepseek": { "models": { "deepseek-chat": { "id": "deepseek-chat", "cost": { "input": 0.14, "output": 0.28, "cache_read": 0.028 } } } },
              "openrouter": { "models": { "meta-llama/llama-4": { "id": "meta-llama/llama-4", "cost": { "input": 0.2, "output": 0.6 } } } },
              "zhipuai": { "models": { "glm-5-turbo": { "id": "glm-5-turbo", "cost": { "input": 6, "output": 24 } } } },
              "zai": { "models": {
                "glm-5-turbo": { "id": "glm-5-turbo", "cost": { "input": 1.2, "output": 4, "cache_read": 0.24 } },
                "glm-4.7-flash": { "id": "glm-4.7-flash", "cost": { "input": 0, "output": 0 } },
                "glm-5.1": { "id": "glm-5.1", "cost": { "input": 9, "output": 9 } } } },
              "xai": { "models": { "grok-4-old": { "id": "grok-4-old", "cost": { "input": 3, "output": 15, "context_over_200k": { "input": 6, "output": 30 } } } } }
            }"#,
        )
    }

    #[test]
    fn opencode_catalog_prices_only_what_the_list_lacks_and_only_from_the_vendor() {
        let b = PriceBook::default_book().with_catalog(catalog());
        let t = tokens(1_000_000, 1_000_000, 0, 0, 1_000_000);
        assert_eq!(cost(&b, "deepseek-chat", &t, 0, None, None), Some(0.448));
        assert!(b.from_catalog("deepseek-chat") && b.from_catalog("deepseek-chat-20260101"));
        // the vendor's own entry, not the China site's CNY figures
        assert_eq!(cost(&b, "glm-5-turbo", &t, 0, None, None), Some(5.44));
        // a verified price beats the catalog's
        assert_eq!(cost(&b, "glm-5.1", &t, 0, None, None), Some(6.06));
        assert!(!b.from_catalog("glm-5.1"));
        assert_eq!(cost(&b, "grok-4-old", &t, 300_000, None, None), Some(42.0), "context_over_200k is the long-context price");
        // only resellers have it, or it is free: no price
        assert_eq!(cost(&b, "llama-4", &t, 0, None, None), None);
        assert_eq!(cost(&b, "glm-4.7-flash", &t, 0, None, None), None);
        assert_eq!(b.catalog_entries(["deepseek-chat", "glm-5.1", "llama-4"]).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["deepseek-chat"]);
        assert!(catalog_prices("not json").is_empty());
        let huge = catalog_prices(r#"{"deepseek": {"models": {"deepseek-x": {"id": "deepseek-x", "cost": {"input": 1e308, "output": 1}}}}}"#);
        assert!(huge.is_empty(), "a price past the cap is no price");
    }

    #[test]
    fn web_search_fee_is_per_request() {
        let b = PriceBook::default_book();
        let t = Tokens::default();
        let c = b
            .cost(&CostInput { model: "claude-sonnet-5", tokens: &t, request_input: 0, web_search_requests: 3, speed: None, inference_geo: None, ts_ms: None })
            .unwrap();
        assert!((c.web_search - 0.03).abs() < 1e-12);
    }

    #[test]
    fn cache_savings_net_out_the_write_premium() {
        let b = PriceBook::default_book();
        // opus 5.5: input 4, read 0.2, 5m write 5, 1h write 8 ($/1M)
        let t = tokens(0, 1_000_000, 1_000_000, 0, 0);
        let s = b
            .cache_savings(&CostInput { model: "claude-opus-5-5", tokens: &t, request_input: 0, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None })
            .unwrap();
        assert!((s - (3.8 - 1.0)).abs() < 1e-9, "{s}");
        let t = tokens(0, 0, 1_000_000, 1_000_000, 0);
        let s = b
            .cache_savings(&CostInput { model: "claude-opus-5-5", tokens: &t, request_input: 0, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None })
            .unwrap();
        assert!((s + 4.0).abs() < 1e-9, "{s}"); // a 1h write nobody read: pure premium
        assert!(b.cache_savings(&CostInput { model: "nope", tokens: &t, request_input: 0, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: None }).is_none());
    }

    #[test]
    fn rejects_unknown_schema() {
        assert!(PriceBook::from_json(r#"{"schema_version":2,"updated_at":"x","models":[]}"#).is_err());
    }

    #[test]
    fn rejects_rates_and_files_it_cannot_price_correctly() {
        let edit = |f: &dyn Fn(&mut PricingFile)| {
            let mut file: PricingFile = serde_json::from_str(DEFAULT_PRICING_JSON).unwrap();
            f(&mut file);
            PriceBook::from_json(&serde_json::to_string(&file).unwrap())
        };
        assert!(edit(&|_| {}).is_ok());
        assert!(matches!(edit(&|f| f.models[0].rates.input = -1.0), Err(PricingError::Invalid(_))));
        assert!(matches!(edit(&|f| f.models[0].rates.input = 1e308), Err(PricingError::Invalid(_))), "finite, but its cost would not be");
        assert!(edit(&|f| f.models[0].rates.cache_read = Some(-0.1)).is_err());
        assert!(edit(&|f| f.models[0].long_context = Some(LongContext { threshold: 1, rates: Rates { input: 1.0, output: -2.0, ..Default::default() } })).is_err());
        assert!(edit(&|f| {
            f.models[0].speed_multipliers.insert("fast".into(), -2.0);
        })
        .is_err());
        assert!(edit(&|f| f.models[0].web_search_per_1k = Some(-10.0)).is_err());
        assert!(edit(&|f| f.models[0].off_peak = Some(OffPeak { multiplier: 0.5, peak_hours_utc: vec![[10, 4]] })).is_err());
        assert!(edit(&|f| f.models[0].off_peak = Some(OffPeak { multiplier: -1.0, peak_hours_utc: vec![] })).is_err());
        assert!(edit(&|f| f.currency = "EUR".into()).is_err());
        assert!(edit(&|f| f.unit = "per_token".into()).is_err());
        assert!(edit(&|f| {
            let id = f.models[0].id.to_ascii_uppercase();
            f.models[1].aliases.push(id);
        })
        .is_err());
        assert!(edit(&|f| {
            f.user_aliases.insert("my-model".into(), "no-such-model".into());
        })
        .is_err());
        // a file without a unit (older copies) is per million tokens
        assert!(PriceBook::from_json(r#"{"schema_version":1,"updated_at":"x","models":[]}"#).is_ok());
        assert!(edit(&|f| {
            let later = |day| LaterRates { from: chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap(), rates: Rates { input: 1.0, output: 2.0, ..Default::default() }, long_context: None, speed_multipliers: None };
            f.models[0].later = vec![later("2027-02-01"), later("2027-01-01")];
        })
        .is_err());
        assert!(edit(&|f| {
            let m = f.models.iter_mut().find(|m| m.id == "gpt-6.2-sol").unwrap();
            m.later[0].speed_multipliers = Some(HashMap::from([("ultrafast".into(), -6.0)]));
        })
        .is_err());
    }

    fn speed_cost(book: &PriceBook, model: &str, speed: Option<&str>, request_input: u64, rfc: &str) -> f64 {
        let t = tokens(1_000_000, 0, 0, 0, 0);
        let ms = chrono::DateTime::parse_from_rfc3339(rfc).unwrap().timestamp_millis();
        book.cost(&CostInput { model, tokens: &t, request_input, web_search_requests: 0, speed, inference_geo: None, ts_ms: Some(ms) }).unwrap().total()
    }

    #[test]
    fn gpt_6_2_ultrafast_costs_three_times_through_february_and_six_from_march_2027() {
        let b = PriceBook::default_book();
        let (feb, mar) = ("2027-02-28T23:59:00Z", "2027-03-01T00:00:00Z");
        for (model, input, long_input) in [("gpt-6.2-astra", 8.0, 16.0), ("gpt-6.2-sol", 2.0, 4.0)] {
            let at = |speed, req, rfc| speed_cost(&b, model, speed, req, rfc);
            assert!((at(Some("ultrafast"), 0, feb) - input * 3.0).abs() < 1e-9, "{model}");
            assert!((at(Some("ultrafast"), 0, mar) - input * 6.0).abs() < 1e-9, "{model}");
            assert!((at(Some("ultrafast"), 300_000, feb) - long_input * 3.0).abs() < 1e-9, "{model}: long context");
            assert!((at(Some("ultrafast"), 300_000, mar) - long_input * 6.0).abs() < 1e-9, "{model}: long context");
            // apps up to 1.7.4 skip the dated multiplier, so nothing else may move on that day
            for speed in [None, Some("fast")] {
                for req in [0, 300_000] {
                    assert!((at(speed, req, feb) - at(speed, req, mar)).abs() < 1e-9, "{model} {speed:?} {req}");
                }
            }
        }
        let sent_back: PricingFile = serde_json::from_str(&serde_json::to_string(b.file()).unwrap()).unwrap();
        let sol = sent_back.models.iter().find(|m| m.id == "gpt-6.2-sol").unwrap();
        assert_eq!(sol.later[0].speed_multipliers, Some(HashMap::from([("ultrafast".into(), 6.0)])), "the settings send it back");
    }

    #[test]
    fn an_edited_price_keeps_the_speeds_the_list_gives_now() {
        // saved with input at $9 and Fast at 2x; the list then makes Fast 3x
        let mut base = bundled();
        let opus = base.models.iter_mut().find(|m| m.id == "claude-opus-5-5").unwrap();
        opus.speed_multipliers.insert("fast".into(), 3.0);
        let mut saved = bundled();
        let mine = saved.models.iter_mut().find(|m| m.id == "claude-opus-5-5").unwrap();
        mine.rates.input = 9.0;
        mine.speed_multipliers.insert("fast".into(), 2.0);
        let book = PriceBook::from_user_json(&serde_json::to_string(&saved).unwrap(), &base).unwrap();
        let at = |speed| speed_cost(&book, "claude-opus-5-5", speed, 0, "2026-12-02T00:00:00Z");
        assert!((at(None) - 9.0).abs() < 1e-9, "the edited rate stays");
        assert!((at(Some("fast")) - 27.0).abs() < 1e-9, "the list's Fast multiplier, not the saved one");
    }

    #[test]
    fn a_dated_speed_multiplier_holds_until_a_later_entry_names_that_speed() {
        let mut f = bundled();
        let lc = serde_json::json!({ "threshold": 272000, "input": 4, "output": 15 });
        f.models.iter_mut().find(|m| m.id == "gpt-6.2-sol").unwrap().later = serde_json::from_value(serde_json::json!([
            { "from": "2027-03-01", "input": 2, "output": 10, "long_context": lc, "speed_multipliers": { "ultrafast": 6 } },
            { "from": "2027-06-01", "input": 3, "output": 12, "long_context": lc },
            { "from": "2027-09-01", "input": 3, "output": 12, "long_context": lc, "speed_multipliers": { "fast": 1.5 } }
        ]))
        .unwrap();
        let book = PriceBook::from_file(f.clone()).unwrap();
        let at = |speed, rfc| speed_cost(&book, "gpt-6.2-sol", speed, 0, rfc);
        assert!((at(Some("ultrafast"), "2027-06-01T00:00:00Z") - 18.0).abs() < 1e-9, "new rates, the March multiplier");
        assert!((at(Some("fast"), "2027-06-01T00:00:00Z") - 6.0).abs() < 1e-9, "the model's own");
        assert!((at(Some("ultrafast"), "2027-09-01T00:00:00Z") - 18.0).abs() < 1e-9, "a speed it does not name keeps its multiplier");
        assert!((at(Some("fast"), "2027-09-01T00:00:00Z") - 4.5).abs() < 1e-9);
        assert!((at(Some("unknown"), "2027-09-01T00:00:00Z") - 3.0).abs() < 1e-9, "standard");

        f.models.iter_mut().find(|m| m.id == "gpt-6.2-sol").unwrap().later[2].speed_multipliers = Some(HashMap::from([("fast".into(), f64::NAN)]));
        assert!(matches!(PriceBook::from_file(f.clone()), Err(PricingError::Invalid(_))));
        f.models.iter_mut().find(|m| m.id == "gpt-6.2-sol").unwrap().later[2].speed_multipliers = Some(HashMap::from([("fast".into(), MAX_RATE * 2.0)]));
        assert!(matches!(checked_list(&serde_json::to_string(&f).unwrap()), Err(PricingError::Invalid(e)) if e.contains("gpt-6.2-sol.later[2] multiplier fast")));
    }

    #[test]
    fn an_edited_price_still_takes_the_lists_dated_speed_change() {
        let mut mine = bundled();
        mine.models.iter_mut().find(|m| m.id == "gpt-6.2-sol").unwrap().rates.input = 1.0;
        let saved = serde_json::to_string(&user_changes(mine, &bundled())).unwrap();
        let book = PriceBook::from_user_json(&saved, &bundled()).unwrap();
        let check = |book: &PriceBook| {
            let at = |speed, req, rfc| speed_cost(book, "gpt-6.2-sol", speed, req, rfc);
            assert!((at(Some("ultrafast"), 0, "2027-02-28T23:59:00Z") - 3.0).abs() < 1e-9, "the user's input price, 3 times");
            assert!((at(Some("ultrafast"), 0, "2027-03-01T00:00:00Z") - 6.0).abs() < 1e-9, "and 6 times from the day");
            assert!((at(Some("fast"), 0, "2027-03-01T00:00:00Z") - 2.0).abs() < 1e-9);
            assert!((at(Some("ultrafast"), 300_000, "2027-03-01T00:00:00Z") - 24.0).abs() < 1e-9, "the long-context tier stays");
        };
        check(&book);
        // saving the form again keeps both the edit and the dated change
        let again = serde_json::to_string(&user_changes(book.file().clone(), &bundled())).unwrap();
        check(&PriceBook::from_user_json(&again, &bundled()).unwrap());
    }

    #[test]
    fn a_dated_price_starts_on_its_day_and_never_reprices_the_past() {
        let b = PriceBook::default_book();
        let t = tokens(1_000_000, 0, 0, 0, 1_000_000);
        let at = |rfc: &str| {
            let ms = chrono::DateTime::parse_from_rfc3339(rfc).unwrap().timestamp_millis();
            b.cost(&CostInput { model: "gemini-3.8-flash", tokens: &t, request_input: 0, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: Some(ms) }).unwrap().total()
        };
        assert!((at("2026-12-31T23:59:00Z") - 4.5).abs() < 1e-9, "introductory 0.75 + 3.75");
        assert!((at("2027-01-01T00:00:00Z") - 9.0).abs() < 1e-9, "1.50 + 7.50 from the first day");
        let mix = tokens(1_000_000, 1_000_000, 0, 0, 1_000_000);
        let writes = tokens(0, 0, 1_000_000, 0, 0);
        let on = |model: &str, t: &Tokens, rfc: &str| {
            let ms = chrono::DateTime::parse_from_rfc3339(rfc).unwrap().timestamp_millis();
            b.cost(&CostInput { model, tokens: t, request_input: 0, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: Some(ms) }).unwrap().total()
        };
        for model in ["gemini-4-carbon", "gemini-4-argon"] {
            assert!((on(model, &mix, "2026-11-30T23:59:00Z") - 12.1).abs() < 1e-9, "{model}: introductory 2 + 0.10 + 10");
            assert!((on(model, &mix, "2026-12-01T00:00:00Z") - 24.2).abs() < 1e-9, "{model}: 4 + 0.20 + 20 from the first day");
        }
        assert!((on("gemini-4-carbon-cyber-permissive", &mix, "2026-11-30T23:59:00Z") - 24.2).abs() < 1e-9, "no introductory price");
        assert!((on("gemini-4-neon-cyber-permissive", &writes, "2027-01-11T23:59:00Z") - 3.0).abs() < 1e-9, "cache writes at the input price");
        assert!((on("gemini-4-neon-cyber-permissive", &writes, "2027-01-12T00:00:00Z") - 3.75).abs() < 1e-9);
    }

    fn cost_on(book: &PriceBook, model: &str, request_input: u64, rfc: &str) -> f64 {
        let t = tokens(1_000_000, 0, 0, 0, 0);
        let ms = chrono::DateTime::parse_from_rfc3339(rfc).unwrap().timestamp_millis();
        book.cost(&CostInput { model, tokens: &t, request_input, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: Some(ms) }).unwrap().total()
    }

    #[test]
    fn a_price_shown_as_it_is_in_force_and_saved_unchanged_keeps_its_dated_prices() {
        // Gemini 4 Carbon's introductory price ended on 2026-12-01
        let dec = chrono::DateTime::parse_from_rfc3339("2026-12-05T00:00:00Z").unwrap().timestamp_millis();
        let shown = shown_on(&bundled(), dec);
        let carbon = shown.models.iter().find(|m| m.id == "gemini-4-carbon").unwrap();
        assert_eq!((carbon.rates.input, carbon.rates.output), (4.0, 20.0), "the price in force");
        assert!(user_changes(shown.clone(), &bundled()).models.is_empty(), "nothing the user changed");
        let check = |book: &PriceBook| {
            assert!((cost_on(book, "gemini-4-carbon", 0, "2026-11-20T00:00:00Z") - 2.0).abs() < 1e-9, "November keeps the introductory price");
            assert!((cost_on(book, "gemini-4-carbon", 0, "2026-12-05T00:00:00Z") - 4.0).abs() < 1e-9);
        };
        check(&PriceBook::from_user_json(&serde_json::to_string(&user_changes(shown.clone(), &bundled())).unwrap(), &bundled()).unwrap());
        // a whole list saved as shown reads the same
        check(&PriceBook::from_user_json(&serde_json::to_string(&shown).unwrap(), &bundled()).unwrap());

        // a price typed over the one shown is the user's on every day, as before
        let mut mine = shown;
        mine.models.iter_mut().find(|m| m.id == "gemini-4-carbon").unwrap().rates.input = 5.0;
        let book = PriceBook::from_user_json(&serde_json::to_string(&user_changes(mine, &bundled())).unwrap(), &bundled()).unwrap();
        assert!((cost_on(&book, "gemini-4-carbon", 0, "2026-11-20T00:00:00Z") - 5.0).abs() < 1e-9);
    }

    #[test]
    fn a_saved_list_keeps_edits_and_follows_the_bundled_list_elsewhere() {
        // the settings send the dated prices back with the edit
        let mut saved: PricingFile = serde_json::from_str(DEFAULT_PRICING_JSON).unwrap();
        let edited = saved.models.iter_mut().find(|m| m.id == "gemini-3.7-flash").unwrap();
        assert!(!edited.later.is_empty());
        edited.rates.input = 0.5;
        let book = PriceBook::from_user_json(&serde_json::to_string(&saved).unwrap(), &bundled()).unwrap();
        assert!((cost_on(&book, "gemini-3.8-flash", 0, "2027-03-01T00:00:00Z") - 1.5).abs() < 1e-9, "unedited: the bundled later price");
        assert!((cost_on(&book, "gemini-3.7-flash", 0, "2026-12-01T00:00:00Z") - 0.5).abs() < 1e-9, "edited: the user's price");
        assert!((cost_on(&book, "gemini-3.7-flash", 0, "2027-03-01T00:00:00Z") - 0.5).abs() < 1e-9, "and still after the bundled change");
        assert!(book.lookup("gemini-3.7-flash").unwrap().later.is_empty());

        let kept = user_changes(saved, &bundled());
        let ids: Vec<&str> = kept.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gemini-3.7-flash"], "only the edited model is saved");
    }

    #[test]
    fn a_newer_shared_list_carries_new_prices_under_the_users_own() {
        let tomorrow = (chrono::Utc::now().date_naive() + chrono::Days::new(1)).to_string();
        let mut fetched = bundled();
        fetched.updated_at.clone_from(&tomorrow);
        fetched.models.iter_mut().find(|m| m.id == "claude-opus-5-5").unwrap().rates.input = 3.0;
        let later = serde_json::from_value(serde_json::json!({ "from": "2027-01-01", "input": 5, "output": 25 })).unwrap();
        fetched.models.iter_mut().find(|m| m.id == "claude-sonnet-5-5").unwrap().later = vec![later];
        let mut new = fetched.models[0].clone();
        new.id = "claude-next".into();
        new.aliases.clear();
        fetched.models.push(new);
        let base = base(Some(&serde_json::to_string(&fetched).unwrap()));
        assert_eq!(base.updated_at, tomorrow);

        // the user typed a price for a model no list has and changed Sonnet's
        let mut mine = bundled();
        mine.models.iter_mut().find(|m| m.id == "claude-sonnet-5-5").unwrap().rates.input = 9.0;
        let mut own = mine.models[0].clone();
        own.id = "my-local-model".into();
        own.provider = "custom".into();
        own.aliases.clear();
        mine.models.push(own);
        let saved = serde_json::to_string(&user_changes(mine, &bundled())).unwrap();

        let b = PriceBook::from_user_json(&saved, &base).unwrap();
        assert_eq!(b.lookup("claude-opus-5-5").unwrap().rates.input, 3.0, "an untouched model takes the new price");
        assert!(b.lookup("claude-next").is_some(), "a new model arrives without an app update");
        assert_eq!(b.lookup("claude-sonnet-5-5").unwrap().rates.input, 9.0, "the user's price stays");
        assert!((cost_on(&b, "claude-sonnet-5-5", 0, "2027-03-01T00:00:00Z") - 9.0).abs() < 1e-9, "a dated change in the new list does not replace it");
        assert!(b.lookup("my-local-model").is_some(), "and so does the user's own model");
        assert_eq!(b.file().updated_at, tomorrow);
    }

    #[test]
    fn a_dated_price_change_moves_the_long_context_tier_too() {
        let mut f = bundled();
        let at_gpt = f.models.iter().position(|m| m.id == "gpt-5.4").unwrap();
        f.models[at_gpt].later = serde_json::from_value(serde_json::json!([{ "from": "2027-01-01", "input": 3, "output": 18 }])).unwrap();
        assert!(PriceBook::from_file(f.clone()).is_err(), "a tier left out of a dated change is refused, not read as none");
        f.models[at_gpt].later = serde_json::from_value(serde_json::json!([
            { "from": "2027-01-01", "input": 3, "output": 18, "long_context": { "threshold": 272000, "input": 6, "output": 27 } },
            { "from": "2027-06-01", "input": 4, "output": 20, "long_context": { "threshold": 400000, "input": 8, "output": 30 } }
        ]))
        .unwrap();
        let book = PriceBook::from_file(f).unwrap();
        let at = |req, rfc| cost_on(&book, "gpt-5.4", req, rfc);
        assert!((at(300_000, "2026-12-31T23:59:00Z") - 5.0).abs() < 1e-9, "the old long-context price before the day");
        assert!((at(300_000, "2027-01-01T00:00:00Z") - 6.0).abs() < 1e-9, "the new one from it");
        assert!((at(100_000, "2027-01-01T00:00:00Z") - 3.0).abs() < 1e-9);
        assert!((at(300_000, "2027-06-01T00:00:00Z") - 4.0).abs() < 1e-9, "below the later entry's own threshold");
        assert!((at(500_000, "2027-06-01T00:00:00Z") - 8.0).abs() < 1e-9);

        let t = tokens(1_000_000, 0, 0, 0, 0);
        let ms = |rfc| chrono::DateTime::parse_from_rfc3339(rfc).unwrap().timestamp_millis();
        let req = |rfc| CostInput { model: "gpt-5.4", tokens: &t, request_input: 300_000, web_search_requests: 0, speed: None, inference_geo: None, ts_ms: Some(ms(rfc)) };
        assert!((book.long_context_premium(&req("2027-01-01T00:00:00Z")).unwrap() - 3.0).abs() < 1e-9);
        assert!(!book.is_long_context(&req("2027-06-01T00:00:00Z")));
        assert_eq!(book.long_context_premium(&req("2027-06-01T00:00:00Z")), Some(0.0));
    }

    #[test]
    fn an_old_full_list_does_not_take_a_since_corrected_price_for_an_edit() {
        // 0.5.3 and earlier saved every model, Sonnet 5.5 with the 0.2 cache read fixed on 2026-10-10
        let full = |updated_at: &str, input: f64| {
            let mut f = bundled();
            f.updated_at = updated_at.into();
            let s = f.models.iter_mut().find(|m| m.id == "claude-sonnet-5-5").unwrap();
            s.rates.cache_read = Some(0.2);
            s.rates.input = input;
            serde_json::to_string(&f).unwrap()
        };
        let sonnet = |s: &str| PriceBook::from_user_json(s, &bundled()).unwrap().lookup("claude-sonnet-5-5").unwrap().rates.clone();
        let shipped = bundled().models.into_iter().find(|m| m.id == "claude-sonnet-5-5").unwrap().rates;
        assert_eq!(sonnet(&full("2026-10-09", 2.0)), shipped);
        let edited = sonnet(&full("2026-10-09", 9.0));
        assert_eq!((edited.input, edited.cache_read), (9.0, Some(0.1)), "the user's own edit stays");
        assert_eq!(sonnet(&full("2026-10-10", 2.0)).cache_read, Some(0.2), "typed after the fix, it is the user's");

        let book = PriceBook::from_user_json(&full("2026-10-09", 2.0), &bundled()).unwrap();
        assert!(user_changes(book.file().clone(), &bundled()).models.is_empty(), "saving again forgets it");
    }

    #[test]
    fn the_repositorys_own_list_passes_as_a_shared_list() {
        // installed apps fetch this very file; one they refuse leaves them on older prices
        checked_list(DEFAULT_PRICING_JSON).unwrap();
        assert!(bundled().day().is_some());
    }

    #[test]
    fn a_shared_list_that_lost_models_or_is_older_is_not_taken() {
        let mut cut = bundled();
        cut.models.truncate(3);
        assert!(checked_list(&serde_json::to_string(&cut).unwrap()).is_err(), "a cut-short download");
        assert_eq!(base(Some(&serde_json::to_string(&cut).unwrap())).models.len(), bundled().models.len());

        let mut old = bundled();
        old.updated_at = "2020-01-01".into();
        assert_eq!(base(Some(&serde_json::to_string(&old).unwrap())).updated_at, bundled().updated_at, "the app's own list is newer");
        assert_eq!(base(Some("not json")).updated_at, bundled().updated_at);
    }

    #[test]
    fn a_shared_list_with_a_bad_or_future_date_is_not_taken() {
        let today = chrono::Utc::now().date_naive();
        let dated = |d: &str| {
            let mut l = bundled();
            l.updated_at = d.into();
            l.models.iter_mut().find(|m| m.id == "claude-opus-5-5").unwrap().rates.input = 3.0;
            serde_json::to_string(&l).unwrap()
        };
        let opus = |f: PricingFile| f.models.into_iter().find(|m| m.id == "claude-opus-5-5").unwrap().rates.input;
        for bad in ["2062-11-12".to_string(), (today + chrono::Days::new(2)).to_string(), "2026-13-01".into(), "soon".into(), String::new()] {
            assert!(checked_list(&dated(&bad)).is_err(), "{bad}");
            // a copy saved before this check does not shadow the bundled list either
            assert_eq!(opus(base(Some(&dated(&bad)))), 4.0, "{bad}");
        }
        let tomorrow = (today + chrono::Days::new(1)).to_string();
        assert_eq!(opus(base(Some(&dated(&tomorrow)))), 3.0, "a day ahead, for time zones");
    }

    #[test]
    fn a_shared_list_that_dropped_an_alias_is_not_taken() {
        let shared = |f: &dyn Fn(&mut PricingFile)| {
            let mut l = bundled();
            f(&mut l);
            checked_list(&serde_json::to_string(&l).unwrap())
        };
        let dropped = shared(&|l| l.models.iter_mut().find(|m| m.id == "claude-haiku-4-5").unwrap().aliases.clear());
        assert!(matches!(dropped, Err(PricingError::Invalid(e)) if e.contains("claude-haiku-4-5-20251001")));
        // a name that becomes a model of its own still prices its requests
        assert!(shared(&|l| {
            let m = l.models.iter_mut().find(|m| m.id == "claude-opus-4-6").unwrap();
            let mut own = m.clone();
            m.aliases.clear();
            own.id = "claude-opus-4-6-thinking".into();
            own.aliases.clear();
            l.models.push(own);
        })
        .is_ok());
    }

    #[test]
    fn in_force_and_shown_on_merge_dated_speed_multipliers_and_stay_unedited_on_save() {
        let feb = chrono::DateTime::parse_from_rfc3339("2027-02-28T23:59:00Z").unwrap().timestamp_millis();
        let mar = chrono::DateTime::parse_from_rfc3339("2027-03-01T00:00:00Z").unwrap().timestamp_millis();
        let shown_feb = shown_on(&bundled(), feb);
        let shown_mar = shown_on(&bundled(), mar);
        for id in ["gpt-6.2-astra", "gpt-6.2-sol"] {
            let before = shown_feb.models.iter().find(|m| m.id == id).unwrap();
            let after = shown_mar.models.iter().find(|m| m.id == id).unwrap();
            assert_eq!(before.speed_multipliers.get("ultrafast"), Some(&3.0), "{id} before March");
            assert_eq!(before.speed_multipliers.get("fast"), Some(&2.0), "{id} fast before March");
            assert_eq!(after.speed_multipliers.get("ultrafast"), Some(&6.0), "{id} from March");
            assert_eq!(after.speed_multipliers.get("fast"), Some(&2.0), "{id} fast stays from base");
        }
        assert!(user_changes(shown_mar.clone(), &bundled()).models.is_empty(), "shown_on saved unchanged is no edit");

        // multiple chained later entries merge speed multipliers chronologically
        let mut f = bundled();
        let lc = serde_json::json!({ "threshold": 272000, "input": 4, "output": 15 });
        f.models.iter_mut().find(|m| m.id == "gpt-6.2-sol").unwrap().later = serde_json::from_value(serde_json::json!([
            { "from": "2027-03-01", "input": 2, "output": 10, "long_context": lc, "speed_multipliers": { "ultrafast": 6 } },
            { "from": "2027-06-01", "input": 3, "output": 12, "long_context": lc },
            { "from": "2027-09-01", "input": 3, "output": 12, "long_context": lc, "speed_multipliers": { "fast": 1.5 } }
        ]))
        .unwrap();
        let sep = chrono::DateTime::parse_from_rfc3339("2027-09-15T00:00:00Z").unwrap().timestamp_millis();
        let sol = f.models.iter().find(|m| m.id == "gpt-6.2-sol").unwrap().in_force(sep);
        assert_eq!(sol.speed_multipliers.get("ultrafast"), Some(&6.0));
        assert_eq!(sol.speed_multipliers.get("fast"), Some(&1.5));
        assert_eq!(sol.rates.input, 3.0);
    }

    #[test]
    fn non_base_pricing_edits_survive_user_changes_and_reload() {
        let base = bundled();
        let roundtrip = |edit: &dyn Fn(&mut PricingFile)| -> PriceBook {
            let mut mine = base.clone();
            edit(&mut mine);
            let saved = serde_json::to_string(&user_changes(mine, &base)).unwrap();
            let book = PriceBook::from_user_json(&saved, &base).unwrap();
            let saved_again = serde_json::to_string(&user_changes(book.file().clone(), &base)).unwrap();
            PriceBook::from_user_json(&saved_again, &base).unwrap()
        };

        // 1. long_context edited without touching base rates
        let b = roundtrip(&|f| {
            let m = f.models.iter_mut().find(|m| m.id == "gpt-5.6-sol").unwrap();
            m.long_context.as_mut().unwrap().threshold = 200_000;
            m.long_context.as_mut().unwrap().rates.input = 12.0;
        });
        assert!((cost_on(&b, "gpt-5.6-sol", 210_000, "2026-12-01T00:00:00Z") - 12.0).abs() < 1e-9);

        // 2. web_search_per_1k edited without touching base rates
        let b = roundtrip(&|f| {
            f.models.iter_mut().find(|m| m.id == "claude-sonnet-5").unwrap().web_search_per_1k = Some(25.0);
        });
        assert_eq!(b.lookup("claude-sonnet-5").unwrap().web_search_per_1k, Some(25.0));

        // 3. speed_multipliers edited without touching base rates
        let b = roundtrip(&|f| {
            f.models.iter_mut().find(|m| m.id == "claude-opus-5-5").unwrap().speed_multipliers.insert("fast".into(), 4.0);
        });
        assert!((speed_cost(&b, "claude-opus-5-5", Some("fast"), 0, "2026-12-01T00:00:00Z") - 16.0).abs() < 1e-9);

        // 4. geo_multipliers edited without touching base rates
        let b = roundtrip(&|f| {
            f.models.iter_mut().find(|m| m.id == "claude-opus-5-5").unwrap().geo_multipliers.insert("us".into(), 1.25);
        });
        assert_eq!(b.lookup("claude-opus-5-5").unwrap().geo_multipliers.get("us"), Some(&1.25));

        // 5. off_peak edited without touching base rates
        let b = roundtrip(&|f| {
            f.models.iter_mut().find(|m| m.id == "deepseek-v4-pro").unwrap().off_peak = Some(OffPeak { multiplier: 0.25, peak_hours_utc: vec![[0, 12]] });
        });
        assert_eq!(b.lookup("deepseek-v4-pro").unwrap().off_peak.as_ref().map(|o| o.multiplier), Some(0.25));
    }
}

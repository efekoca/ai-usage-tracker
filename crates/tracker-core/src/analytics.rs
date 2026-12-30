//! UI aggregations. Periods and daily buckets use the user's local time zone.

use crate::accounts::MAIN_LIMIT;
use crate::capture::antigravity_limits::GEMINI_POOL;
use crate::model::{Accuracy, LimitSnapshot, Provider, Tokens, Tool};
use crate::pricing::{Cost, CostInput, PriceBook};
use crate::store::{EventRow, ProjectRow, Store};
use chrono::{Datelike, Days, Months, NaiveDate, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub type Result<T> = std::result::Result<T, rusqlite::Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Period {
    Today,
    Days7,
    Month1,
    Months3,
    Months6,
    Year1,
    All,
    Custom { from: NaiveDate, to: NaiveDate },
}

/// Half-open interval `[from_ms, to_ms)` in UTC epoch milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub from_ms: i64,
    pub to_ms: i64,
}

impl Range {
    /// The same number of local calendar days right before this range (DST-safe: a day that
    /// is 23 or 25 hours long still counts as one day).
    pub fn previous<Tz: TimeZone>(&self, tz: &Tz) -> Range {
        let first = local_date(tz, self.from_ms);
        let days = (local_date(tz, self.to_ms - 1) - first).num_days().max(0) as u64 + 1;
        Range { from_ms: start_of_day(tz, first.checked_sub_days(Days::new(days)).unwrap_or(first)), to_ms: self.from_ms }
    }

    /// [`Range::previous`] cut to the part of this range that has passed by `now_ms`, at the same
    /// local time: today until 09:00 compares with yesterday until 09:00, not all of yesterday.
    pub fn previous_until<Tz: TimeZone>(&self, tz: &Tz, now_ms: i64) -> Range {
        self.cut_like(self.previous(tz), tz, now_ms)
    }

    /// `prev`, an earlier period, cut to the part of this range that has passed by `now_ms`: the same
    /// number of days from its start, then the same local time.
    pub fn cut_like<Tz: TimeZone>(&self, prev: Range, tz: &Tz, now_ms: i64) -> Range {
        if now_ms <= self.from_ms || now_ms >= self.to_ms {
            return prev;
        }
        let Some(now) = tz.timestamp_millis_opt(now_ms).single().map(|d| d.naive_local()) else { return prev };
        let day = (now.date() - local_date(tz, self.from_ms)).num_days().max(0) as u64;
        let cut = local_date(tz, prev.from_ms)
            .checked_add_days(Days::new(day))
            .and_then(|d| tz.from_local_datetime(&d.and_time(now.time())).earliest())
            .map_or(prev.from_ms + (now_ms - self.from_ms), |t| t.timestamp_millis());
        Range { to_ms: cut.clamp(prev.from_ms, prev.to_ms), ..prev }
    }
}

/// Local midnight of `d` (DST-safe: the earliest instant of that local date).
pub fn start_of_day<Tz: TimeZone>(tz: &Tz, d: NaiveDate) -> i64 {
    let naive = d.and_hms_opt(0, 0, 0).unwrap();
    // midnight skipped by a clock jump: the first minute of the day that came, or of the next day
    // when the whole day was skipped
    (0..48 * 60)
        .find_map(|m| tz.from_local_datetime(&(naive + chrono::Duration::minutes(m))).earliest())
        .map_or(0, |t| t.timestamp_millis())
}

pub fn local_date<Tz: TimeZone>(tz: &Tz, ms: i64) -> NaiveDate {
    tz.timestamp_millis_opt(ms).single().map(|d| d.date_naive()).unwrap_or_default()
}

/// Ten years, so the dense daily series stays bounded.
pub const MAX_RANGE_DAYS: u64 = 3660;

pub fn period_range<Tz: TimeZone>(period: Period, tz: &Tz, now_ms: i64, first_event_ms: Option<i64>) -> Range {
    let today = local_date(tz, now_ms);
    let end = start_of_day(tz, today + Days::new(1));
    let since = |d: NaiveDate| Range { from_ms: start_of_day(tz, d), to_ms: end };
    let months_back = |m: u32| today.checked_sub_months(Months::new(m)).map(|d| d + Days::new(1)).unwrap_or(today);
    let oldest = |last: NaiveDate| last - Days::new(MAX_RANGE_DAYS - 1);
    match period {
        Period::Today => since(today),
        Period::Days7 => since(today - Days::new(6)),
        // "last 30 days" (not a calendar month, which would be 28–31 days)
        Period::Month1 => since(today - Days::new(29)),
        Period::Months3 => since(months_back(3)),
        Period::Months6 => since(months_back(6)),
        Period::Year1 => since(months_back(12)),
        Period::All => since(first_event_ms.map(|ms| local_date(tz, ms)).unwrap_or(today).min(today).max(oldest(today))),
        Period::Custom { from, to } => {
            let bounds = |d: NaiveDate| d.clamp(NaiveDate::from_ymd_opt(1970, 1, 1).unwrap(), NaiveDate::from_ymd_opt(9999, 12, 30).unwrap());
            let (a, b) = (bounds(from.min(to)), bounds(from.max(to)));
            Range { from_ms: start_of_day(tz, a.max(oldest(b))), to_ms: start_of_day(tz, b + Days::new(1)) }
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Filter {
    #[serde(default)]
    pub tools: Vec<Tool>,
    #[serde(default)]
    pub clients: Vec<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub projects: Vec<i64>,
    /// Accounts as `provider:id` ([`crate::accounts::Account`]); an empty id (`openai:`) stands
    /// for that provider's requests no evidence ties to an account. Tools without accounts never
    /// match.
    #[serde(default)]
    pub accounts: Vec<String>,
}

/// How [`Filter::accounts`] names an account.
pub fn account_key(provider: Provider, id: Option<&str>) -> String {
    format!("{}:{}", provider.as_str(), id.unwrap_or_default())
}

impl Filter {
    /// Whether the filter lets every request through.
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty() && self.clients.is_empty() && self.models.is_empty() && self.projects.is_empty() && self.accounts.is_empty()
    }

    pub fn matches(&self, e: &EventRow) -> bool {
        (self.tools.is_empty() || self.tools.contains(&e.tool))
            && (self.clients.is_empty() || e.client.as_ref().is_some_and(|c| self.clients.contains(c)))
            && (self.models.is_empty() || self.models.contains(&e.model))
            && (self.projects.is_empty() || e.project_id.is_some_and(|p| self.projects.contains(&p)))
            && (self.accounts.is_empty() || e.tool.provider().is_some_and(|p| self.accounts.contains(&account_key(p, e.account.as_deref()))))
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Totals {
    pub events: u64,
    pub tokens: Tokens,
    pub total_tokens: u64,
    /// API-equivalent cost of the priced part.
    pub cost: Cost,
    pub cost_usd: f64,
    pub unpriced_events: u64,
    pub unpriced_tokens: u64,
    /// Net API-equivalent saving from prompt caching (reads minus write premium), priced part.
    pub cache_savings_usd: f64,
    /// Reads and writes of requests whose model logs its cache writes: Claude always, an OpenAI
    /// model only when its requests in the period report any (older Codex logs carry reads only).
    pub cache_read_with_writes: u64,
    pub cache_write_with_reads: u64,
}

impl Totals {
    /// Adds one request with its cost (`None` = unpriced) and net cache saving.
    pub fn add_event(&mut self, e: &EventRow, cost: Option<&Cost>, savings: f64) {
        self.add(e, cost, savings)
    }

    fn add(&mut self, e: &EventRow, cost: Option<&Cost>, savings: f64) {
        self.add_counted(e, cost, savings, e.tool.provider() == Some(Provider::Anthropic))
    }

    /// `reuse`: whether its cache reads and writes count toward reuse (see [`cache_writers`]).
    pub(crate) fn add_counted(&mut self, e: &EventRow, cost: Option<&Cost>, savings: f64, reuse: bool) {
        self.events += 1;
        self.cache_savings_usd += savings;
        self.tokens.add(&e.tokens);
        self.total_tokens += e.tokens.total();
        if reuse {
            self.cache_read_with_writes += e.tokens.cache_read;
            self.cache_write_with_reads += e.tokens.cache_write;
        }
        match cost {
            Some(c) => {
                self.cost.add(c);
                self.cost_usd += c.total();
            }
            None => {
                self.unpriced_events += 1;
                self.unpriced_tokens += e.tokens.total();
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub key: String,
    pub label: String,
    /// Project groups only: the user asked to hide this project's name.
    pub hidden: bool,
    pub totals: Totals,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayPoint {
    /// Local calendar date, `YYYY-MM-DD`.
    pub date: String,
    pub tokens: u64,
    pub cost_usd: f64,
    pub events: u64,
    /// Requests without a price, which `cost_usd` leaves out.
    pub unpriced_events: u64,
    pub by_tool: BTreeMap<String, u64>,
    pub cost_by_tool: BTreeMap<String, f64>,
    /// Prompt tokens (uncached input + cache read + cache write) and the cached part.
    pub prompt_tokens: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cache_savings_usd: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct HourPoint {
    /// Local clock hour, 0 to 23.
    pub hour: u32,
    pub tokens: u64,
    pub cost_usd: f64,
    pub events: u64,
    pub by_tool: BTreeMap<String, u64>,
    pub cost_by_tool: BTreeMap<String, f64>,
    /// As in [`DayPoint`].
    pub prompt_tokens: u64,
    pub cache_read: u64,
}

impl HourPoint {
    pub(crate) fn add(&mut self, e: &EventRow, cost: Option<&Cost>) {
        let usd = cost.map(Cost::total).unwrap_or(0.0);
        self.tokens += e.tokens.total();
        self.cost_usd += usd;
        self.events += 1;
        *self.by_tool.entry(e.tool.as_str().to_owned()).or_default() += e.tokens.total();
        *self.cost_by_tool.entry(e.tool.as_str().to_owned()).or_default() += usd;
        self.prompt_tokens += e.tokens.input + e.tokens.cache_read + e.tokens.cache_write;
        self.cache_read += e.tokens.cache_read;
    }
}

/// 24 empty local hours.
pub(crate) fn day_hours() -> Vec<HourPoint> {
    (0..24).map(|hour| HourPoint { hour, ..HourPoint::default() }).collect()
}

/// One bucket of the period immediately before `Report::range`, aligned index-for-index with
/// `Report::hourly` (single-day ranges) or `Report::daily` (multi-day ranges).
#[derive(Debug, Clone, Serialize)]
pub struct PreviousPoint {
    /// Local calendar date of this comparison bucket, `YYYY-MM-DD`.
    pub date: String,
    pub tokens: u64,
    pub cost_usd: f64,
    pub by_tool: BTreeMap<String, u64>,
    pub cost_by_tool: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub range: Range,
    pub totals: Totals,
    /// Same-length period immediately before `range`, for trend arrows.
    pub previous: Totals,
    /// Local start timestamp of the full comparison period before `range` (for zoomed overlays).
    pub previous_from_ms: i64,
    /// Bucket-aligned totals of the comparison period before `range`; empty when that period has no use.
    pub previous_series: Vec<PreviousPoint>,
    pub by_tool: Vec<Group>,
    pub by_client: Vec<Group>,
    pub by_model: Vec<Group>,
    /// `by_model` split by reasoning effort, for the models with a request whose effort is known.
    pub by_effort: Vec<EffortGroup>,
    pub by_project: Vec<Group>,
    pub daily: Vec<DayPoint>,
    /// A range of one local day by the hour, up to the current hour while the day runs; empty for longer ranges.
    pub hourly: Vec<HourPoint>,
    /// `[weekday Mon=0..Sun=6][hour 0..23]` total tokens, local time.
    pub heatmap: Vec<Vec<u64>>,
    /// `[weekday Mon=0..Sun=6][hour 0..23]` API-equivalent cost in USD, local time.
    pub heatmap_cost: Vec<Vec<f64>>,
    /// `[weekday Mon=0..Sun=6][hour 0..23]` request count, local time.
    pub heatmap_events: Vec<Vec<u64>>,
    pub peak_day: Option<DayPoint>,
    pub peak_hour: Option<u32>,
    pub peak_weekday: Option<u32>,
    pub days_in_range: u32,
    pub active_days: u32,
    pub avg_daily_tokens: f64,
    pub avg_daily_cost: f64,
    pub unpriced_models: Vec<String>,
    /// Models priced only from OpenCode's model catalog, not from a vendor's page.
    pub catalog_models: Vec<String>,
    pub by_accuracy: BTreeMap<String, u64>,
}

fn input_of(e: &EventRow) -> CostInput<'_> {
    CostInput {
        model: &e.model,
        tokens: &e.tokens,
        request_input: e.request_input,
        web_search_requests: e.web_search,
        speed: e.speed.as_deref(),
        inference_geo: e.inference_geo.as_deref(),
        ts_ms: Some(e.ts_ms),
    }
}

fn cost_of(book: &PriceBook, e: &EventRow) -> Option<Cost> {
    book.cost(&input_of(e))
}

fn savings_of(book: &PriceBook, e: &EventRow) -> f64 {
    book.cache_savings(&input_of(e)).unwrap_or(0.0)
}

/// Which requests count toward cache reuse: Claude's, and those of a tool and model whose requests
/// among `events` log any cache write (older Codex logs carry reads only, whatever another tool
/// logs for the same model).
pub(crate) fn cache_writers<'a>(events: impl Iterator<Item = &'a EventRow>) -> impl Fn(&EventRow) -> bool {
    let models: HashSet<(Tool, String)> = events.filter(|e| e.tokens.cache_write > 0).map(|e| (e.tool, e.model.clone())).collect();
    move |e| e.tool.provider() == Some(Provider::Anthropic) || models.contains(&(e.tool, e.model.clone()))
}

/// Single-pass `Totals` accumulator that matches two-pass [`cache_writers`] without buffering
/// every event in memory: non-Anthropic `cache_read` is held per `(tool, model)` until the pass
/// finishes and flushed into `cache_read_with_writes` only for models that logged a cache write.
#[derive(Default)]
struct TotalsAcc {
    totals: Totals,
    deferred_reads: HashMap<(Tool, String), u64>,
}

impl TotalsAcc {
    fn add(&mut self, e: &EventRow, cost: Option<&Cost>, savings: f64, writers: &mut HashSet<(Tool, String)>) {
        let anthropic = e.tool.provider() == Some(Provider::Anthropic);
        if !anthropic && e.tokens.cache_write > 0 {
            writers.insert((e.tool, e.model.clone()));
        }
        self.totals.add_counted(e, cost, savings, anthropic);
        if !anthropic {
            // An event with `cache_write > 0` always puts `(tool, model)` into `writers`.
            self.totals.cache_write_with_reads += e.tokens.cache_write;
            if e.tokens.cache_read > 0 {
                *self.deferred_reads.entry((e.tool, e.model.clone())).or_default() += e.tokens.cache_read;
            }
        }
    }

    fn finish(mut self, writers: &HashSet<(Tool, String)>) -> Totals {
        for (key, reads) in self.deferred_reads {
            if writers.contains(&key) {
                self.totals.cache_read_with_writes += reads;
            }
        }
        self.totals
    }
}

/// One model's requests at one reasoning effort; `effort` is `None` for those whose log names none.
#[derive(Debug, Clone, Serialize)]
pub struct EffortGroup {
    pub model: String,
    pub effort: Option<String>,
    pub totals: Totals,
}

type GroupMap = HashMap<String, (String, bool, TotalsAcc)>;

fn sorted_groups(map: GroupMap, writers: &HashSet<(Tool, String)>) -> Vec<Group> {
    let mut v: Vec<Group> = map
        .into_iter()
        .map(|(key, (label, hidden, acc))| Group { key, label, hidden, totals: acc.finish(writers) })
        .collect();
    v.sort_by(|a, b| {
        b.totals.cost_usd.total_cmp(&a.totals.cost_usd).then(b.totals.total_tokens.cmp(&a.totals.total_tokens)).then(a.key.cmp(&b.key))
    });
    v
}

pub fn totals_in(store: &Store, book: &PriceBook, range: Range, filter: &Filter) -> Result<Totals> {
    let mut writers = HashSet::new();
    let mut totals = TotalsAcc::default();
    store.for_each_event_between(range.from_ms, range.to_ms, |e| {
        if filter.matches(&e) {
            totals.add(&e, cost_of(book, &e).as_ref(), savings_of(book, &e), &mut writers);
        }
    })?;
    Ok(totals.finish(&writers))
}

/// `now_ms` cuts the previous period to the same elapsed time, so a range still running compares fairly.
pub fn report<Tz: TimeZone>(store: &Store, book: &PriceBook, range: Range, filter: &Filter, tz: &Tz, now_ms: i64) -> Result<Report> {
    let projects: HashMap<i64, ProjectRow> = store.projects()?.into_iter().map(|p| (p.id, p)).collect();

    let mut writers = HashSet::new();
    let mut totals_acc = TotalsAcc::default();
    let (mut by_tool, mut by_client, mut by_model, mut by_project): (GroupMap, GroupMap, GroupMap, GroupMap) =
        (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    // per local day: totals, tokens per tool, cost per tool
    type DayAcc = (Totals, BTreeMap<String, u64>, BTreeMap<String, f64>);
    let mut days: BTreeMap<NaiveDate, DayAcc> = BTreeMap::new();
    let first = local_date(tz, range.from_ms);
    let last = local_date(tz, range.to_ms - 1);
    let mut hours = if first == last { day_hours() } else { Vec::new() };
    let mut heat = vec![vec![0u64; 24]; 7];
    let mut heat_cost = vec![vec![0.0f64; 24]; 7];
    let mut heat_events = vec![vec![0u64; 24]; 7];
    let mut unpriced = BTreeMap::new();
    let mut catalog = std::collections::BTreeSet::new();
    let mut by_accuracy = BTreeMap::new();

    let mut by_effort: HashMap<(String, Option<String>), TotalsAcc> = HashMap::new();

    store.for_each_event_between(range.from_ms, range.to_ms, |e| {
        if !filter.matches(&e) {
            return;
        }
        let c = cost_of(book, &e);
        let sv = savings_of(book, &e);
        by_effort.entry((e.model.clone(), e.effort.clone())).or_default().add(&e, c.as_ref(), sv, &mut writers);
        totals_acc.add(&e, c.as_ref(), sv, &mut writers);
        let mut add = |m: &mut HashMap<String, (String, bool, TotalsAcc)>, key: String, label: String, hidden: bool| {
            m.entry(key).or_insert_with(|| (label, hidden, TotalsAcc::default())).2.add(&e, c.as_ref(), sv, &mut writers);
        };
        add(&mut by_tool, e.tool.as_str().into(), e.tool.as_str().into(), false);
        let client = e.client.clone().unwrap_or_else(|| "unknown".into());
        add(&mut by_client, format!("{}:{client}", e.tool.as_str()), client, false);
        add(&mut by_model, e.model.clone(), e.model.clone(), false);
        match e.project_id.and_then(|id| projects.get(&id)) {
            Some(p) => add(&mut by_project, p.id.to_string(), p.name.clone(), p.hidden),
            None => add(&mut by_project, "none".into(), String::new(), false),
        }
        if c.is_none() {
            *unpriced.entry(e.model.clone()).or_insert(0u64) += 1;
        } else if book.from_catalog(&e.model) {
            catalog.insert(e.model.clone());
        }
        *by_accuracy.entry(e.accuracy.as_str().to_owned()).or_insert(0u64) += 1;

        if let Some(local) = tz.timestamp_millis_opt(e.ts_ms).single() {
            let d = days.entry(local.date_naive()).or_default();
            let usd = c.as_ref().map(Cost::total).unwrap_or(0.0);
            d.0.add(&e, c.as_ref(), sv);
            *d.1.entry(e.tool.as_str().to_owned()).or_insert(0) += e.tokens.total();
            *d.2.entry(e.tool.as_str().to_owned()).or_insert(0.0) += usd;
            let wd = local.weekday().num_days_from_monday() as usize;
            let hr = local.hour() as usize;
            heat[wd][hr] += e.tokens.total();
            heat_cost[wd][hr] += usd;
            heat_events[wd][hr] += 1;
            if let Some(h) = hours.get_mut(hr) {
                h.add(&e, c.as_ref());
            }
        }
    })?;
    let totals = totals_acc.finish(&writers);

    if (range.from_ms..range.to_ms).contains(&now_ms)
        && let Some(now) = tz.timestamp_millis_opt(now_ms).single()
    {
        hours.truncate(now.hour() as usize + 1);
    }

    // One streaming read for the full period before `range`: feeds both the elapsed-matched
    // `previous` totals and the bucket-aligned `previous_series` for the chart comparison overlay.
    let prev_full = range.previous(tz);
    let prev_until = range.previous_until(tz, now_ms);
    let mut prev_writers = HashSet::new();
    let mut prev_acc = TotalsAcc::default();
    let mut prev_any = false;
    type PrevAcc = (u64, f64, BTreeMap<String, u64>, BTreeMap<String, f64>);
    let mut prev_days: HashMap<NaiveDate, PrevAcc> = HashMap::new();
    let mut prev_hours: Vec<PrevAcc> = if first == last { vec![(0, 0.0, BTreeMap::new(), BTreeMap::new()); 24] } else { Vec::new() };
    if prev_full.from_ms < prev_full.to_ms {
        store.for_each_event_between(prev_full.from_ms, prev_full.to_ms, |e| {
            if !filter.matches(&e) {
                return;
            }
            let c = cost_of(book, &e);
            let usd = c.as_ref().map(Cost::total).unwrap_or(0.0);
            if e.ts_ms < prev_until.to_ms {
                prev_acc.add(&e, c.as_ref(), savings_of(book, &e), &mut prev_writers);
            }
            if let Some(local) = tz.timestamp_millis_opt(e.ts_ms).single() {
                let tool = e.tool.as_str().to_owned();
                if first == last {
                    let hr = local.hour() as usize;
                    // Only flag prior data on a running single-day range if it falls within the visible hours
                    if hr < hours.len() {
                        prev_any = true;
                    }
                    if let Some(slot) = prev_hours.get_mut(hr) {
                        slot.0 += e.tokens.total();
                        slot.1 += usd;
                        *slot.2.entry(tool.clone()).or_default() += e.tokens.total();
                        *slot.3.entry(tool).or_default() += usd;
                    }
                } else {
                    prev_any = true;
                    let slot = prev_days.entry(local.date_naive()).or_default();
                    slot.0 += e.tokens.total();
                    slot.1 += usd;
                    *slot.2.entry(tool.clone()).or_default() += e.tokens.total();
                    *slot.3.entry(tool).or_default() += usd;
                }
            }
        })?;
    }
    let previous = prev_acc.finish(&prev_writers);

    // dense daily series over the whole range
    let mut daily = Vec::new();
    let mut d = first;
    while d <= last {
        let (t, by_tool, cost_by_tool) = days.remove(&d).unwrap_or_default();
        daily.push(DayPoint {
            date: d.to_string(),
            tokens: t.total_tokens,
            cost_usd: t.cost_usd,
            events: t.events,
            unpriced_events: t.unpriced_events,
            by_tool,
            cost_by_tool,
            prompt_tokens: t.tokens.input + t.tokens.cache_read + t.tokens.cache_write,
            cache_read: t.tokens.cache_read,
            cache_write: t.tokens.cache_write,
            cache_savings_usd: t.cache_savings_usd,
        });
        let Some(next) = d.succ_opt() else { break };
        d = next;
    }

    let previous_series = if !prev_any {
        Vec::new()
    } else if first == last {
        let prev_date = local_date(tz, prev_full.from_ms).to_string();
        prev_hours
            .into_iter()
            .take(hours.len())
            .map(|(tokens, cost_usd, by_tool, cost_by_tool)| PreviousPoint { date: prev_date.clone(), tokens, cost_usd, by_tool, cost_by_tool })
            .collect()
    } else {
        let mut out = Vec::with_capacity(daily.len());
        let mut pd = local_date(tz, prev_full.from_ms);
        for _ in 0..daily.len() {
            let (tokens, cost_usd, by_tool, cost_by_tool) = prev_days.remove(&pd).unwrap_or_default();
            out.push(PreviousPoint { date: pd.to_string(), tokens, cost_usd, by_tool, cost_by_tool });
            let Some(next) = pd.succ_opt() else { break };
            pd = next;
        }
        out
    };
    let days_in_range = daily.len() as u32;
    let active_days = daily.iter().filter(|p| p.events > 0).count() as u32;
    let peak_day = daily.iter().filter(|p| p.tokens > 0).max_by_key(|p| p.tokens).cloned();
    let hour_sums: Vec<u64> = (0..24).map(|h| heat.iter().map(|row| row[h]).sum()).collect();
    let peak_hour = hour_sums.iter().enumerate().filter(|(_, v)| **v > 0).max_by_key(|(_, v)| **v).map(|(h, _)| h as u32);
    let peak_weekday =
        heat.iter().enumerate().map(|(i, r)| (i, r.iter().sum::<u64>())).filter(|(_, v)| *v > 0).max_by_key(|(_, v)| *v).map(|(i, _)| i as u32);
    let denom = days_in_range.max(1) as f64;

    let known: HashSet<String> = by_effort.keys().filter(|(_, effort)| effort.is_some()).map(|(m, _)| m.clone()).collect();
    let mut by_effort: Vec<EffortGroup> = by_effort
        .into_iter()
        .filter(|((m, _), _)| known.contains(m))
        .map(|((model, effort), acc)| EffortGroup { model, effort, totals: acc.finish(&writers) })
        .collect();
    by_effort.sort_by(|a, b| {
        a.model.cmp(&b.model).then(b.totals.cost_usd.total_cmp(&a.totals.cost_usd)).then(b.totals.total_tokens.cmp(&a.totals.total_tokens)).then(a.effort.cmp(&b.effort))
    });

    Ok(Report {
        range,
        avg_daily_tokens: totals.total_tokens as f64 / denom,
        avg_daily_cost: totals.cost_usd / denom,
        totals,
        previous,
        previous_from_ms: prev_full.from_ms,
        previous_series,
        by_tool: sorted_groups(by_tool, &writers),
        by_client: sorted_groups(by_client, &writers),
        by_model: sorted_groups(by_model, &writers),
        by_effort,
        by_project: sorted_groups(by_project, &writers),
        daily,
        hourly: hours,
        heatmap: heat,
        heatmap_cost: heat_cost,
        heatmap_events: heat_events,
        peak_day,
        peak_hour,
        peak_weekday,
        days_in_range,
        active_days,
        unpriced_models: unpriced.into_keys().collect(),
        catalog_models: catalog.into_iter().collect(),
        by_accuracy,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitState {
    /// Observation is inside its current window.
    Fresh,
    /// The window has reset since the observation; current use is unknown (≥ 0).
    Reset,
    /// No reset time known and the observation is older than one window.
    Stale,
    /// Used after the reading, or the reading is over a day old. The real value is most likely
    /// higher, but lower when the provider granted a reset in between.
    Behind,
}

/// Live readers refresh every few minutes, so a reading this recent still counts as current.
pub const BEHIND_GRACE_MS: i64 = 10 * 60_000;
/// Use on another device or the web fills the same limit without reaching the local logs.
pub const MAX_FRESH_AGE_MS: i64 = 24 * 3_600_000;
/// A reading this recent shows the limits still arrive some other way than the CLI that says it
/// is signed out; an older one, even of a window still running, shows nothing of the kind.
pub const LIVE_READING_MS: i64 = 15 * 60_000;

/// User-defined budget for a window, used only when no real limit reading exists.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Threshold {
    pub provider: Provider,
    pub window: String,
    #[serde(default)]
    pub tokens: Option<u64>,
    #[serde(default)]
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectShare {
    pub project_id: Option<i64>,
    pub name: String,
    pub hidden: bool,
    pub totals: Totals,
    /// Fraction (0–1) of the window's usage: of the reading's rises when there are any (see
    /// [`split_rises`]), else of the local cost (by tokens if any request is unpriced).
    pub share: f64,
    /// `share × used_pct` — always an estimate.
    pub estimated_pct: Option<f64>,
    /// The share of requests no evidence ties to an account, shown apart (not as a project) on
    /// the view of the account in use: they may be its use, but are never claimed for it.
    pub unknown_account: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LimitView {
    pub provider: Provider,
    /// Codex or Claude account the view belongs to, when the archive holds more than one (see
    /// [`crate::accounts::accounts`]); `None` there for an account no evidence names.
    pub account: Option<String>,
    /// The provider's account in use: the one its newest reading belongs to. Always true for a
    /// provider without accounts. Views of other accounts show only on the Limits page.
    pub active: bool,
    pub limit_id: String,
    pub window: String,
    pub window_minutes: Option<i64>,
    pub used_pct: Option<f64>,
    pub resets_at: Option<i64>,
    pub observed_ms: Option<i64>,
    pub source: String,
    pub status: Option<String>,
    pub plan: Option<String>,
    pub accuracy: Accuracy,
    pub state: LimitState,
    pub window_start_ms: Option<i64>,
    /// The local logs tell this window's requests apart; false for a Codex pool besides the main
    /// one, whose requests do not name it.
    pub local_usage: bool,
    /// Usage recorded in local logs since the window started (exact counts). Always empty when
    /// `local_usage` is false.
    pub window_usage: Totals,
    /// Usage after the reading (`Behind` only): what the reading does not include yet.
    pub usage_since: Totals,
    /// Pace of the current window from its recent readings (current readings only).
    pub forecast: Option<crate::insights::Forecast>,
    pub projects: Vec<ProjectShare>,
    /// Estimated part of `used_pct` that rose while this computer sent no request (the web, a
    /// phone, cloud tasks, another computer); current readings only, `None` when none did.
    pub unlogged_pct: Option<f64>,
    /// A five-hour window whose week is full: none of it can be used until the week resets,
    /// whatever its own percentage says.
    pub blocked: bool,
}

pub fn window_minutes(window: &str) -> Option<i64> {
    match window {
        "five_hour" => Some(300),
        "one_day" => Some(1440),
        "seven_day" | "seven_day_opus" | "seven_day_sonnet" | "seven_day_fable" => Some(10080),
        "thirty_day" => Some(43200),
        // a stored or imported damaged duration counts as unknown
        w => w.strip_suffix('m').and_then(|n| n.parse().ok()).filter(|m| (1..=crate::model::MAX_WINDOW_MINUTES).contains(m)),
    }
}

fn provider_tools(p: Provider) -> &'static [Tool] {
    match p {
        Provider::Anthropic => &[Tool::ClaudeCode],
        Provider::OpenAI => &[Tool::Codex],
        Provider::Google => &[Tool::Antigravity],
    }
}

/// A Claude Code request to another vendor's model behind an Anthropic-style endpoint goes through
/// no Claude plan. A request whose model was not logged is taken as Claude's.
pub(crate) fn on_plan(tool: Tool, model: &str) -> bool {
    on_plan_lc(tool, &model.to_ascii_lowercase())
}

fn on_plan_lc(tool: Tool, model_lc: &str) -> bool {
    tool.provider() != Some(Provider::Anthropic) || model_lc.contains("claude") || model_lc == "unknown"
}

pub(crate) fn counts_toward(provider: Provider, limit_id: &str, window: &str, e: &EventRow) -> bool {
    if !provider_tools(provider).contains(&e.tool) {
        return false;
    }
    counts_toward_model_lc(provider, limit_id, window, e.tool, &e.model.to_ascii_lowercase())
}

/// Model-only half of [`counts_toward`] assuming `provider_tools(provider).contains(&tool)` already
/// passed and `model_lc` is lowercased ASCII.
fn counts_toward_model_lc(provider: Provider, limit_id: &str, window: &str, tool: Tool, model_lc: &str) -> bool {
    let family = match window {
        "seven_day_opus" => Some("opus"),
        "seven_day_sonnet" => Some("sonnet"),
        "seven_day_fable" => Some("fable"),
        _ => None,
    };
    // Antigravity's Gemini models and its other models (Claude, GPT-OSS) have separate pools
    let pool = match (provider, limit_id) {
        (Provider::Google, "") => true,
        (Provider::Google, GEMINI_POOL) => model_lc.starts_with("gemini"),
        (Provider::Google, _) => !model_lc.starts_with("gemini"),
        _ => logs_pool(provider, limit_id),
    };
    on_plan_lc(tool, model_lc) && pool && family.is_none_or(|f| model_lc.contains(f))
}

/// Whether the local logs tell which requests a pool counted: a Codex request does not name the
/// pool it used, so only the main one, which every request fills, is credited with them.
pub(crate) fn logs_pool(provider: Provider, limit_id: &str) -> bool {
    provider != Provider::OpenAI || limit_id.is_empty() || limit_id == MAIN_LIMIT
}

/// Another account's limits stay on the Limits page this long after its last reading: by then
/// every window it had has reset.
pub const OTHER_ACCOUNT_MS: i64 = 14 * 86_400_000;

pub fn limits_view(store: &Store, book: &PriceBook, now_ms: i64, thresholds: &[Threshold]) -> Result<Vec<LimitView>> {
    limits_view_inner(store, book, now_ms, thresholds, true)
}

/// Lighter version of [`limits_view`] for callers that do not display per-window usage totals,
/// project shares, unlogged percentages, or post-reading usage totals (tray, widget, panel,
/// routing, opener, CLI). All summary fields (`state`, `used_pct`, `resets_at`, `forecast`,
/// `blocked`, `plan`, `active`, `account`, and user-threshold percentages) match [`limits_view`].
pub fn limits_summary(store: &Store, book: &PriceBook, now_ms: i64, thresholds: &[Threshold]) -> Result<Vec<LimitView>> {
    limits_view_inner(store, book, now_ms, thresholds, false)
}

fn limits_view_inner(store: &Store, book: &PriceBook, now_ms: i64, thresholds: &[Threshold], include_usage: bool) -> Result<Vec<LimitView>> {
    // a provider's readings are told apart by account only when the archive holds more than one
    let several = crate::accounts::several(store)?;
    // newest reading per (provider, account, limit_id, window) across all sources: Claude's
    // desktop history, Cowork and Claude Code readings describe the same account-wide pool
    type Key = (String, Option<String>, String, String);
    let mut newest: BTreeMap<Key, LimitSnapshot> = BTreeMap::new();
    // the latest reset a source told, with the use the newest reading of it read then
    let mut known_reset: HashMap<Key, (i64, i64, Option<f64>)> = HashMap::new();
    let full_read = |s: &LimitSnapshot| [crate::capture::claude_usage::SOURCE, crate::capture::codex_limits::SOURCE, crate::capture::antigravity_limits::SOURCE].contains(&s.source.as_str());
    let mut current_plan: HashMap<(Provider, Option<String>), (i64, String)> = HashMap::new();
    let mut last_read: HashMap<(Provider, Option<String>, String), i64> = HashMap::new();
    // Collect latest valid readings per multi-account provider directly from `latest_owned_limits()`
    // so `accounts::pick_in_use` avoids redundant full scans whenever all readings are <= `now_ms`.
    let mut latest_by_provider: HashMap<Provider, Vec<crate::accounts::LatestReading>> = HashMap::new();
    let mut has_future_reading: HashSet<Provider> = HashSet::new();
    for (s, raw_owner) in store.latest_owned_limits()? {
        if several.contains(&s.provider)
            && raw_owner.as_deref() != Some(crate::accounts::NAMELESS)
            && (s.provider != Provider::OpenAI || s.tool == Tool::Codex)
        {
            if s.ts_ms > now_ms {
                has_future_reading.insert(s.provider);
            } else {
                latest_by_provider.entry(s.provider).or_default().push(crate::accounts::LatestReading {
                    ts_ms: s.ts_ms,
                    owner: raw_owner.clone(),
                    source: s.source.clone(),
                    used_pct: s.used_pct,
                });
            }
        }
        let owner = raw_owner.filter(|_| several.contains(&s.provider));
        if owner.as_deref() == Some(crate::accounts::NAMELESS) {
            continue;
        }
        // every source's own rows, also those a newer reading of another source hides
        if let Some(plan) = &s.plan {
            let e = current_plan.entry((s.provider, owner.clone())).or_insert((s.ts_ms, plan.clone()));
            if s.ts_ms > e.0 {
                *e = (s.ts_ms, plan.clone());
            }
        }
        if full_read(&s) {
            let t = last_read.entry((s.provider, owner.clone(), s.source.clone())).or_insert(s.ts_ms);
            *t = (*t).max(s.ts_ms);
        }
        let k = (s.provider.as_str().to_owned(), owner, s.limit_id.clone(), s.window.clone());
        if let Some(r) = s.resets_at_ms().map(|ms| ms / 1000) {
            let e = known_reset.entry(k.clone()).or_insert((r, s.ts_ms, s.used_pct));
            // sources round a reset differently: within that, the newer reading tells the use
            if r > e.0 + crate::accounts::SAME_WINDOW_S || (r >= e.0 - crate::accounts::SAME_WINDOW_S && s.ts_ms > e.1) {
                *e = (r.max(e.0), s.ts_ms, s.used_pct);
            }
        }
        match newest.get(&k) {
            Some(cur) if cur.ts_ms >= s.ts_ms => {}
            _ => {
                newest.insert(k, s);
            }
        }
    }
    // a reading without a reset time (Claude's desktop history) still belongs to the window
    // another source knows the end of, as long as that end comes after it and its use has not
    // fallen since (a window that started again early)
    for (k, s) in newest.iter_mut() {
        if s.resets_at.is_none()
            && let Some(&(r, _, then)) = known_reset.get(k)
            && r.saturating_mul(1000) > s.ts_ms
            && !matches!((s.used_pct, then), (Some(now), Some(then)) if now + 10.0 < then)
        {
            s.resets_at = Some(r);
        }
    }
    // a provider without accounts has one view per window, all in use
    let mut active: HashMap<Provider, Option<String>> = HashMap::new();
    for &p in &several {
        let hint = (!has_future_reading.contains(&p)).then(|| latest_by_provider.get(&p).map(Vec::as_slice).unwrap_or(&[]));
        if let Some(o) = crate::accounts::pick_in_use(store, p, now_ms, hint)? {
            active.insert(p, o);
        }
    }
    // drop windows that belong to a plan the account no longer has (e.g. a monthly window on an old plan)
    let snaps: Vec<(Option<String>, LimitSnapshot)> = newest
        .into_iter()
        .filter(|((_, owner, _, _), s)| match (&s.plan, current_plan.get(&(s.provider, owner.clone()))) {
            (Some(p), Some((_, cur))) => p == cur,
            _ => true,
        })
        .map(|((_, owner, _, _), s)| (owner, s))
        .collect();

    // these reads list every window the provider reports, so a window a newer read leaves out is
    // no longer reported (Claude's Opus week): once it is over, it goes

    struct KeptSnap<'a> {
        s: &'a LimitSnapshot,
        is_active: bool,
        account: Option<Option<&'a str>>,
        unowned: bool,
        minutes: Option<i64>,
        dur_ms: Option<i64>,
        reset_ms: Option<i64>,
        state: LimitState,
        start: Option<i64>,
        age: i64,
        needs_since: bool,
        track_usage: bool,
        /// Earliest event timestamp this window can ever match (`i64::MAX` if it needs no events).
        lo_ts: i64,
    }

    let events_upper = now_ms.saturating_add(1);
    let mut min_from: Option<i64> = None;
    let mut note_from = |from: i64| {
        if from < events_upper {
            min_from = Some(min_from.map_or(from, |cur| cur.min(from)));
        }
    };

    let mut kept_snaps: Vec<KeptSnap<'_>> = Vec::with_capacity(snaps.len());
    let mut covered: HashSet<(Provider, &str)> = HashSet::new();
    for (owner, s) in &snaps {
        let is_active = active.get(&s.provider).is_none_or(|a| a == owner);
        // another account's view counts only that account's requests; a provider without
        // accounts counts all of its own
        let account = several.contains(&s.provider).then_some(owner.as_deref());
        // requests of no known account may be the account in use's, so its reading is not taken
        // as current after them, and their share is shown apart rather than as use from elsewhere
        let unowned = is_active && account.is_some_and(|a| a.is_some());
        let minutes = window_minutes(&s.window);
        let dur_ms = minutes.map(|m| m * 60_000);
        let reset_ms = s.resets_at_ms();
        let age = now_ms.saturating_sub(s.ts_ms);
        let state = match (reset_ms, dur_ms) {
            (Some(r), _) if r <= now_ms => LimitState::Reset,
            (None, Some(d)) if age > d => LimitState::Stale,
            _ => LimitState::Fresh,
        };
        if !is_active && (now_ms - s.ts_ms > OTHER_ACCOUNT_MS || (owner.is_none() && matches!(state, LimitState::Reset | LimitState::Stale))) {
            continue;
        }
        if matches!(state, LimitState::Reset | LimitState::Stale)
            && full_read(s)
            && last_read.get(&(s.provider, owner.clone(), s.source.clone())).is_some_and(|&t| t > s.ts_ms)
        {
            continue;
        }
        // In summary mode, readings older than `MAX_FRESH_AGE_MS` already become `Behind` without
        // scanning local events; full mode still computes `usage_since` for the Limits page.
        let needs_since = state == LimitState::Fresh && age >= BEHIND_GRACE_MS && (include_usage || age <= MAX_FRESH_AGE_MS);
        if needs_since {
            note_from(s.ts_ms.saturating_add(1));
        }
        // a window that reset began again no earlier than its reset
        let start = dur_ms.map(|d| match reset_ms {
            Some(r) if r > now_ms => r - d,
            Some(r) => r.max(now_ms - d),
            // nothing used and no end: no window was open when it was read (an idle Antigravity pool)
            None if s.used_pct == Some(0.0) => s.ts_ms.max(now_ms - d),
            None => now_ms - d,
        });
        let track_usage = include_usage && start.is_some() && logs_pool(s.provider, &s.limit_id);
        let mut lo_ts = i64::MAX;
        if needs_since {
            lo_ts = lo_ts.min(s.ts_ms.saturating_add(1));
        }
        if track_usage && let Some(st) = start {
            lo_ts = lo_ts.min(st);
            note_from(st);
        }
        if is_active {
            covered.insert((s.provider, s.window.as_str()));
        }
        kept_snaps.push(KeptSnap { s, is_active, account, unowned, minutes, dur_ms, reset_ms, state, start, age, needs_since, track_usage, lo_ts });
    }

    let mut kept_thresholds: Vec<(&Threshold, i64, i64, Option<Option<&str>>)> = Vec::new();
    for t in thresholds {
        // another account's reading does not stand in for the account in use
        if covered.contains(&(t.provider, t.window.as_str())) {
            continue;
        }
        let Some(minutes) = window_minutes(&t.window) else { continue };
        let start = now_ms - minutes * 60_000;
        note_from(start);
        covered.insert((t.provider, t.window.as_str()));
        let account = active.get(&t.provider).map(Option::as_deref);
        kept_thresholds.push((t, minutes, start, account));
    }

    let projects: HashMap<i64, ProjectRow> = if include_usage {
        store.projects()?.into_iter().map(|p| (p.id, p)).collect()
    } else {
        HashMap::new()
    };

    let mut snap_since: Vec<Totals> = (0..kept_snaps.len()).map(|_| Totals::default()).collect();
    let mut snap_acc: Vec<WindowAcc> = kept_snaps
        .iter()
        .map(|k| WindowAcc {
            track_rises: k.track_usage
                && k.state == LimitState::Fresh
                && k.age <= MAX_FRESH_AGE_MS
                && k.s.used_pct.is_some_and(|u| u > 0.0)
                && k.reset_ms.is_some()
                && k.dur_ms.is_some(),
            ..Default::default()
        })
        .collect();
    let mut thresh_acc: Vec<WindowAcc> = (0..kept_thresholds.len()).map(|_| WindowAcc::default()).collect();

    // Stream the single widest required event window once without buffering every `EventRow`.
    if let Some(from) = min_from {
        store.for_each_event_between(from, events_upper, |e| {
            let mut priced: Option<(Option<Cost>, f64)> = None;
            let mut price = |e: &EventRow| -> (Option<Cost>, f64) {
                *priced.get_or_insert_with(|| (cost_of(book, e), savings_of(book, e)))
            };
            let mut model_lc: Option<String> = None;
            for ((k, since), acc) in kept_snaps.iter().zip(snap_since.iter_mut()).zip(snap_acc.iter_mut()) {
                // Cheap checks first (timestamp, tool enum, account) before lowercasing model name.
                if e.ts_ms < k.lo_ts || !provider_tools(k.s.provider).contains(&e.tool) {
                    continue;
                }
                let mine = of_account(&e, k.account);
                let unknown = !mine && k.unowned && e.account.is_none();
                if !mine && !unknown {
                    continue;
                }
                let lc = model_lc.get_or_insert_with(|| e.model.to_ascii_lowercase());
                if !counts_toward_model_lc(k.s.provider, &k.s.limit_id, &k.s.window, e.tool, lc) {
                    continue;
                }
                if k.needs_since && e.ts_ms > k.s.ts_ms {
                    if include_usage {
                        let (c, sv) = price(&e);
                        since.add(&e, c.as_ref(), sv);
                    } else {
                        since.events += 1;
                    }
                    if acc.track_rises {
                        acc.track_rises = false;
                        acc.requests = Vec::new();
                    }
                }
                if k.track_usage
                    && let Some(st) = k.start
                    && e.ts_ms >= st
                {
                    let (c, sv) = price(&e);
                    acc.add(&e, c.as_ref(), sv, unknown, true);
                }
            }
            for ((t, _, start, account), acc) in kept_thresholds.iter().zip(thresh_acc.iter_mut()) {
                if e.ts_ms < *start || !provider_tools(t.provider).contains(&e.tool) || !of_account(&e, *account) {
                    continue;
                }
                let lc = model_lc.get_or_insert_with(|| e.model.to_ascii_lowercase());
                if counts_toward_model_lc(t.provider, "", &t.window, e.tool, lc) {
                    let (c, sv) = price(&e);
                    acc.add(&e, c.as_ref(), sv, false, include_usage);
                }
            }
        })?;
    }

    let mut out = Vec::with_capacity(kept_snaps.len() + kept_thresholds.len());
    for ((k, since), acc) in kept_snaps.into_iter().zip(snap_since).zip(snap_acc) {
        let KeptSnap { s, is_active, account, minutes, dur_ms, reset_ms, mut state, start, age, track_usage, .. } = k;
        if state == LimitState::Fresh && (since.events > 0 || age > MAX_FRESH_AGE_MS) {
            state = LimitState::Behind;
        }
        // project shares of a limit only make sense against a current reading
        let used = if state == LimitState::Fresh { s.used_pct } else { None };
        let reads = match (state, reset_ms, dur_ms, s.used_pct) {
            (LimitState::Fresh, Some(r), Some(d), Some(_)) => store.pool_readings(s.provider, &s.limit_id, &s.window, account, r - d, now_ms)?,
            _ => Vec::new(),
        };
        let forecast = match (state, reset_ms, dur_ms, s.used_pct) {
            (LimitState::Fresh, Some(r), Some(d), Some(cur)) => Some(crate::insights::forecast(now_ms, cur, r, d, crate::insights::restarted(&reads))),
            _ => None,
        };
        // with no request to weigh, every rise of a pool the logs cannot tell would read as use elsewhere
        let (usage, shares, unlogged) = match start {
            Some(st) if track_usage => acc.finish(&projects, st, used, &reads),
            _ => (Totals::default(), Vec::new(), None),
        };
        out.push(LimitView {
            provider: s.provider,
            account: account.flatten().map(str::to_owned),
            active: is_active,
            limit_id: s.limit_id.clone(),
            window: s.window.clone(),
            window_minutes: minutes,
            used_pct: s.used_pct,
            resets_at: reset_ms.map(|ms| ms / 1000),
            observed_ms: Some(s.ts_ms),
            source: s.source.clone(),
            status: s.status.clone(),
            plan: s.plan.clone(),
            accuracy: s.accuracy,
            state,
            window_start_ms: start,
            local_usage: logs_pool(s.provider, &s.limit_id),
            window_usage: usage,
            usage_since: if include_usage { since } else { Totals::default() },
            forecast,
            projects: shares,
            unlogged_pct: unlogged,
            blocked: false,
        });
    }

    // user thresholds fill in windows without any real reading
    for ((t, minutes, start, account), acc) in kept_thresholds.into_iter().zip(thresh_acc) {
        let (usage, mut shares, _) = if include_usage {
            acc.finish(&projects, start, None, &[])
        } else {
            (acc.total, Vec::new(), None)
        };
        let pct = match (t.cost_usd, t.tokens) {
            (Some(c), _) if c > 0.0 => Some(usage.cost_usd / c * 100.0),
            (_, Some(n)) if n > 0 => Some(usage.total_tokens as f64 / n as f64 * 100.0),
            _ => None,
        };
        for sh in &mut shares {
            sh.estimated_pct = pct.map(|p| p * sh.share);
        }
        out.push(LimitView {
            provider: t.provider,
            account: account.flatten().map(str::to_owned),
            active: true,
            limit_id: String::new(),
            window: t.window.clone(),
            window_minutes: Some(minutes),
            used_pct: pct,
            resets_at: None,
            observed_ms: None,
            source: "user_threshold".into(),
            status: None,
            plan: None,
            accuracy: Accuracy::Estimated,
            state: LimitState::Fresh,
            usage_since: Totals::default(),
            forecast: None,
            window_start_ms: Some(start),
            local_usage: true,
            window_usage: if include_usage { usage } else { Totals::default() },
            projects: shares,
            unlogged_pct: None,
            blocked: false,
        });
    }
    // only the all-model week holds every five hours back: Claude's Opus or Sonnet week leaves other
    // models free, and an estimate from a threshold is no proof
    let full: Vec<(Provider, String, Option<String>, bool)> = out
        .iter()
        .filter(|v| v.window == "seven_day" && v.accuracy != Accuracy::Estimated && matches!(v.state, LimitState::Fresh | LimitState::Behind) && v.used_pct.is_some_and(|u| u >= 99.5))
        .map(|v| (v.provider, v.limit_id.clone(), v.account.clone(), v.active))
        .collect();
    for v in out.iter_mut().filter(|v| v.window == "five_hour") {
        v.blocked = full.iter().any(|(p, pool, account, active)| *p == v.provider && *pool == v.limit_id && *account == v.account && *active == v.active);
    }
    // the account in use first, an unknown account last
    out.sort_by(|a, b| {
        (a.provider.as_str(), !a.active, a.account.is_none(), &a.account, a.window_minutes.unwrap_or(i64::MAX), &a.limit_id).cmp(&(
            b.provider.as_str(),
            !b.active,
            b.account.is_none(),
            &b.account,
            b.window_minutes.unwrap_or(i64::MAX),
            &b.limit_id,
        ))
    });
    Ok(out)
}

/// A better account to use now, for a provider with several: see [`route`].
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Route {
    pub provider: Provider,
    /// The account in use; `None` for one no evidence names.
    pub from: Option<String>,
    /// Room left in the account in use: 100 minus its fuller window.
    pub from_room: f64,
    pub to: String,
    pub to_room: f64,
    /// `None` for a plan without a five-hour window (ChatGPT Pro).
    pub five_hour: Option<f64>,
    pub seven_day: f64,
    /// The suggested account's week started again since its last reading, so it holds that
    /// reading's room or more.
    pub renewed: bool,
    pub observed_ms: Option<i64>,
    /// The suggested account made requests after its reading, so it may hold less room than read.
    pub behind: bool,
}

/// An account's room, its five-hour and weekly use, whether its week started again since its
/// reading, when that was taken, and whether it made requests after it.
type Room = (f64, Option<f64>, f64, bool, Option<i64>, bool);

/// The most room an account needs over the one in use before it is suggested; a full account
/// in use takes any account with room.
const ROUTE_MARGIN: f64 = 25.0;

/// For a provider with several Claude or Codex accounts, the account with the most room in both
/// its five-hour and weekly window, when the account in use is full or has clearly less. Only
/// readings count: an account without one for each window, or with a stale one, is never
/// suggested, and a window that started again since its reading counts as empty. Nor is one
/// suggested while the account in use has no current reading: it might have room. A plan
/// without a five-hour window (ChatGPT Pro) is weighed on its week alone. An account whose
/// reading has requests after it goes after those without, and the route says so.
pub fn route(views: &[LimitView]) -> Vec<Route> {
    route_with(views, &|_, _, read| read.map(str::to_owned))
}

/// An account's plan id from (provider, account, the plan its reading names).
pub type PlanOf<'a> = dyn Fn(Provider, Option<&str>, Option<&str>) -> Option<String> + 'a;

/// [`route`] with each account's plan as the app settles it (`plan_of(provider, account, the plan its
/// reading names)`): a reading names Claude's two larger plans both "max", and only the settings
/// tell Max 5x from Ultra, which has no five-hour limit.
pub fn route_with(views: &[LimitView], plan_of: &PlanOf) -> Vec<Route> {
    let plans = crate::plans::PlansFile::bundled();
    let mut out = Vec::new();
    for (provider, pool) in [(Provider::Anthropic, ""), (Provider::OpenAI, "codex")] {
        let mine: Vec<&LimitView> = views.iter().filter(|v| v.provider == provider && v.limit_id == pool && v.accuracy != Accuracy::Estimated).collect();
        let mut accounts: Vec<Option<&str>> = mine.iter().map(|v| v.account.as_deref()).collect();
        accounts.sort();
        accounts.dedup();
        if accounts.len() < 2 {
            continue;
        }
        let read = |account: Option<&str>, window: &str| -> Option<(f64, bool, Option<i64>, bool)> {
            let v = mine.iter().find(|v| v.account.as_deref() == account && v.window == window)?;
            match v.state {
                LimitState::Fresh => Some((v.used_pct?, false, v.observed_ms, false)),
                LimitState::Behind => Some((v.used_pct?, false, v.observed_ms, true)),
                LimitState::Reset => Some((0.0, true, v.observed_ms, false)),
                LimitState::Stale => None,
            }
        };
        let of = |account: Option<&str>, window: &str| mine.iter().find(|v| v.account.as_deref() == account && v.window == window);
        // not "unread": the account's plan has no such window, and a reading of one that is stale or
        // whose window ended is from before the plan changed. A current one (a limit held until the
        // account is verified) counts.
        let no_five_hour = |account: Option<&str>| {
            of(account, "five_hour").is_none_or(|v| matches!(v.state, LimitState::Stale | LimitState::Reset))
                && of(account, "seven_day")
                    .and_then(|v| plan_of(provider, account, v.plan.as_deref()))
                    .and_then(|p| plans.find(provider, &p))
                    .is_some_and(|p| !p.windows.iter().any(|w| w == "five_hour"))
        };
        let room = |account: Option<&str>| -> Option<Room> {
            let (five, five_behind) = match read(account, "five_hour") {
                _ if no_five_hour(account) => (None, false),
                Some((five, _, _, behind)) => (Some(five), behind),
                None => return None,
            };
            let (week, renewed, seen, week_behind) = read(account, "seven_day")?;
            let fuller = five.unwrap_or(0.0).max(week);
            Some((if fuller >= 99.5 { 0.0 } else { 100.0 - fuller }, five, week, renewed, seen, five_behind || week_behind))
        };
        let Some(active) = mine.iter().find(|v| v.active).map(|v| v.account.as_deref()) else { continue };
        let Some((from_room, ..)) = room(active) else { continue };
        let best = accounts
            .iter()
            .filter(|a| **a != active)
            .filter_map(|a| Some((*a, room(*a)?)))
            .filter(|(a, r)| a.is_some() && r.0 > 0.0 && (from_room <= 0.0 || r.0 - from_room >= ROUTE_MARGIN))
            .max_by(|x, y| (!x.1 .5).cmp(&!y.1 .5).then(x.1 .0.total_cmp(&y.1 .0)));
        if let Some((Some(to), (to_room, five, week, renewed, seen, behind))) = best {
            out.push(Route { provider, from: active.map(str::to_owned), from_room, to: to.to_owned(), to_room, five_hour: five, seven_day: week, renewed, observed_ms: seen, behind });
        }
    }
    out
}

/// `account`: `Some` keeps only that account's requests (`Some(None)`: those of no known account).
pub(crate) fn of_account(e: &EventRow, account: Option<Option<&str>>) -> bool {
    account.is_none_or(|a| e.account.as_deref() == a)
}

type ShareKey = (bool, Option<i64>);
type RisePoint = (i64, ShareKey, f64, u64);

/// Streaming per-window usage and project-share accumulator for [`limits_view_inner`].
#[derive(Default)]
struct WindowAcc {
    total: Totals,
    weighed: Totals,
    // keyed by (no known account, project); the unknown account's requests form one share
    per: HashMap<ShareKey, Totals>,
    requests: Vec<RisePoint>,
    track_rises: bool,
}

impl WindowAcc {
    fn add(&mut self, e: &EventRow, cost: Option<&Cost>, savings: f64, unknown: bool, track_projects: bool) {
        if !unknown {
            self.total.add(e, cost, savings);
        }
        if track_projects {
            self.weighed.add(e, cost, savings);
            let key = if unknown { (true, None) } else { (false, e.project_id) };
            self.per.entry(key).or_default().add(e, cost, savings);
            if self.track_rises {
                self.requests.push((e.ts_ms, key, cost.map_or(0.0, Cost::total), e.tokens.total()));
            }
        }
    }

    fn finish(self, projects: &HashMap<i64, ProjectRow>, from_ms: i64, used_pct: Option<f64>, reads: &[(i64, f64)]) -> (Totals, Vec<ProjectShare>, Option<f64>) {
        let by_cost = self.weighed.cost_usd > 0.0 && self.weighed.unpriced_events == 0;
        let rises = used_pct.filter(|&u| u > 0.0).and_then(|_| {
            let reqs: Vec<_> = self
                .requests
                .into_iter()
                .map(|(ts, key, cost, tokens)| (ts, key, if by_cost { cost } else { tokens as f64 }))
                .collect();
            split_rises(&reqs, reads, from_ms)
        });
        let mut shares: Vec<ProjectShare> = self
            .per
            .into_iter()
            .map(|((unknown_account, pid), t)| {
                let share = if let Some((parts, _)) = &rises {
                    parts.get(&(unknown_account, pid)).copied().unwrap_or(0.0)
                } else if by_cost {
                    t.cost_usd / self.weighed.cost_usd
                } else if self.weighed.total_tokens > 0 {
                    t.total_tokens as f64 / self.weighed.total_tokens as f64
                } else {
                    0.0
                };
                let p = pid.and_then(|id| projects.get(&id));
                ProjectShare {
                    project_id: pid,
                    name: p.map(|p| p.name.clone()).unwrap_or_default(),
                    hidden: p.is_some_and(|p| p.hidden),
                    totals: t,
                    share,
                    estimated_pct: used_pct.map(|u| u * share),
                    unknown_account,
                }
            })
            .collect();
        shares.sort_by(|a, b| b.share.total_cmp(&a.share));
        let unlogged = rises.map(|(_, rest)| rest).filter(|&rest| rest > 0.0).and_then(|rest| used_pct.map(|u| u * rest));
        (self.total, shares, unlogged)
    }
}

/// Splits a window's use (fractions 0–1) through the rises between its readings (`reads`, oldest
/// first). A rise goes, by weight, to the requests sent since the previous rise, and to those of the
/// minutes before it, since a reading can show a request's use only that much later. A rise with no
/// request in that span is use the local logs do not show (the web, a phone, cloud tasks, another
/// computer): the second value. Counting starts again after a reset granted inside the window, and
/// a dip between readings is ignored. `requests` are (time, project, weight), oldest first.
fn split_rises<K: Copy + Eq + std::hash::Hash>(requests: &[(i64, K, f64)], reads: &[(i64, f64)], from_ms: i64) -> Option<(HashMap<K, f64>, f64)> {
    let restart = crate::insights::restarted(reads);
    let first = restart.map_or(0, |t| reads.partition_point(|r| r.0 <= t));
    let mut since = restart.unwrap_or(from_ms);
    let (mut level, mut unlogged) = (0.0, 0.0);
    let mut per: HashMap<K, f64> = HashMap::new();
    for &(ts, pct) in &reads[first..] {
        if pct <= level {
            continue;
        }
        let rise = pct - level;
        let lo = requests.partition_point(|r| r.0 <= since.min(ts - crate::insights::STALE_MS));
        let span = &requests[lo..requests.partition_point(|r| r.0 <= ts)];
        let weight: f64 = span.iter().map(|r| r.2).sum();
        if span.is_empty() {
            unlogged += rise;
        }
        for r in span {
            let part = if weight > 0.0 { r.2 / weight } else { 1.0 / span.len() as f64 };
            *per.entry(r.1).or_default() += rise * part;
        }
        (level, since) = (pct, ts);
    }
    if level <= 0.0 {
        return None;
    }
    per.values_mut().for_each(|v| *v /= level);
    Some((per, unlogged / level))
}

pub fn today<Tz: TimeZone>(tz: &Tz, now_ms: i64) -> Range {
    period_range(Period::Today, tz, now_ms, None)
}

/// API-equivalent spend in the current calendar month, for the monthly budget.
#[derive(Debug, Clone, Serialize)]
pub struct MonthSpend {
    /// The month's first day, `YYYY-MM-DD`.
    pub month: String,
    pub starts_ms: i64,
    pub ends_ms: i64,
    /// Every tool, as an unfiltered report counts it.
    pub spent_usd: f64,
    /// At the average pace since the 1st, as limit forecasts work; none in the month's first tenth.
    pub projected_usd: Option<f64>,
}

pub fn month_spend<Tz: TimeZone>(store: &Store, book: &PriceBook, tz: &Tz, now_ms: i64) -> Result<MonthSpend> {
    let first = local_date(tz, now_ms).with_day(1).expect("every month has a first day");
    let next = first.checked_add_months(Months::new(1)).unwrap_or(first + Days::new(31));
    let (starts_ms, ends_ms) = (start_of_day(tz, first), start_of_day(tz, next));
    let mut spent_usd = 0.0;
    store.for_each_event_between(starts_ms, now_ms + 1, |e| {
        if let Some(c) = cost_of(book, &e) {
            spent_usd += c.total();
        }
    })?;
    let share = (now_ms - starts_ms) as f64 / (ends_ms - starts_ms) as f64;
    Ok(MonthSpend {
        month: first.format("%Y-%m-%d").to_string(),
        starts_ms,
        ends_ms,
        spent_usd,
        projected_usd: (share >= 0.1).then_some(spent_usd / share),
    })
}

/// Per-project breakdown for the Projects view: period efficiency metrics plus current-month spend
/// for optional per-project monthly budgets.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectDetail {
    /// Project id as string (`"42"`), or `"none"` for requests without a project folder.
    pub key: String,
    pub project_id: Option<i64>,
    pub totals: Totals,
    pub active_days: u32,
    pub sessions: u32,
    pub last_seen_ms: Option<i64>,
    pub by_tool: Vec<Group>,
    pub top_models: Vec<Group>,
    /// Unfiltered current calendar month spend in USD (matches `MonthSpend`).
    pub month_spent_usd: f64,
    pub month_projected_usd: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectDetails {
    pub month: String,
    pub month_starts_ms: i64,
    pub month_ends_ms: i64,
    pub rows: Vec<ProjectDetail>,
}

pub fn project_details<Tz: TimeZone>(
    store: &Store,
    book: &PriceBook,
    range: Range,
    filter: &Filter,
    tz: &Tz,
    now_ms: i64,
) -> Result<ProjectDetails> {
    let first = local_date(tz, now_ms).with_day(1).expect("every month has a first day");
    let next = first.checked_add_months(Months::new(1)).unwrap_or(first + Days::new(31));
    let (month_starts_ms, month_ends_ms) = (start_of_day(tz, first), start_of_day(tz, next));
    let month_share = (now_ms - month_starts_ms) as f64 / (month_ends_ms - month_starts_ms).max(1) as f64;

    // Period metrics (respecting toolbar filter)
    #[derive(Default)]
    struct Acc {
        project_id: Option<i64>,
        totals: TotalsAcc,
        days: HashSet<NaiveDate>,
        sessions: HashSet<String>,
        last_seen_ms: Option<i64>,
        by_tool: HashMap<String, (String, bool, TotalsAcc)>,
        by_model: HashMap<String, (String, bool, TotalsAcc)>,
    }
    let mut writers = HashSet::new();
    let mut accs: HashMap<String, Acc> = HashMap::new();
    store.for_each_event_between(range.from_ms, range.to_ms, |e| {
        if !filter.matches(&e) {
            return;
        }
        let key = e.project_id.map_or_else(|| "none".into(), |id| id.to_string());
        let c = cost_of(book, &e);
        let sv = savings_of(book, &e);
        let a = accs.entry(key).or_insert_with(|| Acc { project_id: e.project_id, ..Default::default() });
        a.totals.add(&e, c.as_ref(), sv, &mut writers);
        if let Some(local) = tz.timestamp_millis_opt(e.ts_ms).single() {
            a.days.insert(local.date_naive());
        }
        if let Some(s) = e.session_id.as_deref().filter(|s| !s.is_empty()) {
            a.sessions.insert(format!("{}:{s}", e.tool.as_str()));
        }
        a.last_seen_ms = Some(a.last_seen_ms.map_or(e.ts_ms, |prev| prev.max(e.ts_ms)));
        let tk = e.tool.as_str().to_owned();
        a.by_tool.entry(tk.clone()).or_insert_with(|| (tk, false, TotalsAcc::default())).2.add(&e, c.as_ref(), sv, &mut writers);
        a.by_model.entry(e.model.clone()).or_insert_with(|| (e.model.clone(), false, TotalsAcc::default())).2.add(&e, c.as_ref(), sv, &mut writers);
    })?;

    // Current calendar month spend per project (unfiltered, like `month_spend`)
    let mut month_spend_by_key: HashMap<String, f64> = HashMap::new();
    store.for_each_event_between(month_starts_ms, now_ms + 1, |e| {
        if let Some(c) = cost_of(book, &e) {
            let key = e.project_id.map_or_else(|| "none".into(), |id| id.to_string());
            *month_spend_by_key.entry(key).or_default() += c.total();
        }
    })?;
    // Ensure projects with current-month spend also appear when idle in the chosen period (e.g. Today)
    for (key, &spent) in &month_spend_by_key {
        if spent > 0.0 && !accs.contains_key(key) {
            let project_id = if key == "none" { None } else { key.parse::<i64>().ok() };
            accs.insert(key.clone(), Acc { project_id, ..Default::default() });
        }
    }

    let mut rows: Vec<ProjectDetail> = accs
        .into_iter()
        .map(|(key, a)| {
            let month_spent_usd = month_spend_by_key.get(&key).copied().unwrap_or(0.0);
            let month_projected_usd = (month_share >= 0.1 && month_spent_usd > 0.0).then_some(month_spent_usd / month_share);
            let mut top_models = sorted_groups(a.by_model, &writers);
            top_models.truncate(5);
            ProjectDetail {
                key,
                project_id: a.project_id,
                totals: a.totals.finish(&writers),
                active_days: a.days.len() as u32,
                sessions: a.sessions.len() as u32,
                last_seen_ms: a.last_seen_ms,
                by_tool: sorted_groups(a.by_tool, &writers),
                top_models,
                month_spent_usd,
                month_projected_usd,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.totals.cost_usd.total_cmp(&a.totals.cost_usd).then(b.totals.total_tokens.cmp(&a.totals.total_tokens)).then(a.key.cmp(&b.key))
    });

    Ok(ProjectDetails {
        month: first.format("%Y-%m-%d").to_string(),
        month_starts_ms,
        month_ends_ms,
        rows,
    })
}

pub fn age_minutes(now_ms: i64, ts_ms: i64) -> i64 {
    (now_ms - ts_ms).max(0) / 60_000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeSeriesKind {
    Usage,
    Cache,
    Context,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum TimeResolution {
    #[serde(rename = "day")]
    Day,
    #[serde(rename = "6h")]
    Hours6,
    #[serde(rename = "1h")]
    Hour1,
    #[serde(rename = "15m")]
    Min15,
    #[serde(rename = "5m")]
    Min5,
    #[serde(rename = "1m")]
    Min1,
}

impl TimeResolution {
    pub fn bucket_ms(self) -> i64 {
        match self {
            Self::Day => 86_400_000,
            Self::Hours6 => 6 * 3_600_000,
            Self::Hour1 => 3_600_000,
            Self::Min15 => 15 * 60_000,
            Self::Min5 => 5 * 60_000,
            Self::Min1 => 60_000,
        }
    }

    /// Picks a readable bucket step for `span_ms` so every zoom level carries ~10–96 buckets.
    pub fn for_span(span_ms: i64) -> Self {
        const MIN: i64 = 60_000;
        const HOUR: i64 = 3_600_000;
        const DAY: i64 = 86_400_000;
        if span_ms > 8 * DAY {
            Self::Day
        } else if span_ms > 4 * DAY {
            Self::Hours6
        } else if span_ms > 12 * HOUR {
            Self::Hour1
        } else if span_ms > 3 * HOUR {
            Self::Min15
        } else if span_ms > 45 * MIN {
            Self::Min5
        } else {
            Self::Min1
        }
    }
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TimePoint {
    pub start_ms: i64,
    pub end_ms: i64,
    pub events: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_tool: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cost_by_tool: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub prompt_tokens: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub cache_read: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_context: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p90_context: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_context: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimeSeries {
    pub from_ms: i64,
    pub to_ms: i64,
    pub resolution: TimeResolution,
    pub bucket_ms: i64,
    pub points: Vec<TimePoint>,
}

fn start_of_local_hour_block<Tz: TimeZone>(tz: &Tz, ms: i64, block_hours: u32) -> i64 {
    let Some(local) = tz.timestamp_millis_opt(ms).single() else {
        let step = i64::from(block_hours) * 3_600_000;
        return ms - ms.rem_euclid(step);
    };
    let h = (local.hour() / block_hours) * block_hours;
    let d = local.date_naive();
    let Some(naive) = d.and_hms_opt(h, 0, 0) else { return start_of_day(tz, d) };
    tz.from_local_datetime(&naive).earliest().map_or_else(|| start_of_day(tz, d), |t| t.timestamp_millis())
}

fn time_buckets<Tz: TimeZone>(range: Range, resolution: TimeResolution, tz: &Tz) -> Vec<(i64, i64)> {
    const MAX_BUCKETS: usize = MAX_RANGE_DAYS as usize;
    if range.to_ms <= range.from_ms {
        return Vec::new();
    }
    if resolution == TimeResolution::Day {
        let first = local_date(tz, range.from_ms);
        let last = local_date(tz, range.to_ms.saturating_sub(1));
        let mut out = Vec::new();
        let mut d = first;
        while d <= last && out.len() < MAX_BUCKETS {
            let start = start_of_day(tz, d);
            let Some(next) = d.succ_opt() else { break };
            let end = start_of_day(tz, next).max(start + 1);
            out.push((start, end));
            d = next;
        }
        return out;
    }
    let step = resolution.bucket_ms();
    let mut cur = match resolution {
        TimeResolution::Hours6 => start_of_local_hour_block(tz, range.from_ms, 6),
        TimeResolution::Hour1 => start_of_local_hour_block(tz, range.from_ms, 1),
        TimeResolution::Min15 | TimeResolution::Min5 | TimeResolution::Min1 => range.from_ms - range.from_ms.rem_euclid(step),
        TimeResolution::Day => unreachable!(),
    };
    let mut out = Vec::new();
    while cur < range.to_ms && out.len() < MAX_BUCKETS {
        let next = cur.saturating_add(step);
        if next <= cur {
            break;
        }
        out.push((cur, next));
        cur = next;
    }
    out
}

fn nearest_rank_p90(sorted: &[u64]) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (0.9 * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

/// Shifts a half-open `[from_ms, to_ms)` interval backwards by `days` local calendar days,
/// preserving local wall-clock times across DST transitions.
pub fn shift_range_back_days<Tz: TimeZone>(range: Range, days: u64, tz: &Tz) -> Range {
    if days == 0 {
        return range;
    }
    let shift_ts = |ms: i64| -> i64 {
        let Some(local) = tz.timestamp_millis_opt(ms).single() else {
            return ms.saturating_sub((days as i64).saturating_mul(86_400_000));
        };
        let naive = local.naive_local();
        let target_date = naive.date().checked_sub_days(Days::new(days)).unwrap_or(naive.date());
        let target_naive = target_date.and_time(naive.time());
        tz.from_local_datetime(&target_naive)
            .earliest()
            .or_else(|| (1..=120).find_map(|m| tz.from_local_datetime(&(target_naive + chrono::Duration::minutes(m))).earliest()))
            .map_or_else(|| ms.saturating_sub((days as i64).saturating_mul(86_400_000)), |t| t.timestamp_millis())
    };
    Range { from_ms: shift_ts(range.from_ms), to_ms: shift_ts(range.to_ms) }
}

/// Multi-resolution time-series drill-down for zoomed charts: picks an appropriate bucket width
/// (`day`, `6h`, `1h`, `15m`, `5m`, or `1m`) for `range` and aggregates aligned buckets over full
/// bucket boundaries so edge buckets are never clipped.
pub fn time_series<Tz: TimeZone>(store: &Store, book: &PriceBook, kind: TimeSeriesKind, range: Range, filter: &Filter, tz: &Tz) -> Result<TimeSeries> {
    time_series_with_resolution(store, book, kind, range, None, filter, tz)
}

/// Same as [`time_series`], optionally pinning the bucket resolution (used for DST-safe shifted
/// comparison overlays so comparison buckets always match the primary chart's resolution).
pub fn time_series_with_resolution<Tz: TimeZone>(
    store: &Store,
    book: &PriceBook,
    kind: TimeSeriesKind,
    range: Range,
    forced_resolution: Option<TimeResolution>,
    filter: &Filter,
    tz: &Tz,
) -> Result<TimeSeries> {
    let max_span = (MAX_RANGE_DAYS as i64).saturating_mul(86_400_000);
    let clamped = if range.to_ms <= range.from_ms {
        range
    } else if range.to_ms.saturating_sub(range.from_ms) > max_span {
        Range { from_ms: range.to_ms.saturating_sub(max_span), to_ms: range.to_ms }
    } else {
        range
    };
    let resolution = forced_resolution.unwrap_or_else(|| TimeResolution::for_span(clamped.to_ms.saturating_sub(clamped.from_ms)));
    let buckets = time_buckets(clamped, resolution, tz);
    let Some(&(aligned_from, _)) = buckets.first() else {
        return Ok(TimeSeries { from_ms: clamped.from_ms, to_ms: clamped.to_ms, resolution, bucket_ms: resolution.bucket_ms(), points: Vec::new() });
    };
    let aligned_to = buckets.last().map_or(clamped.to_ms, |b| b.1);
    let mut points: Vec<TimePoint> = buckets.iter().map(|&(start_ms, end_ms)| TimePoint { start_ms, end_ms, ..TimePoint::default() }).collect();
    let mut ctx_sizes: Vec<Vec<u64>> = if kind == TimeSeriesKind::Context { vec![Vec::new(); points.len()] } else { Vec::new() };

    store.for_each_event_between(aligned_from, aligned_to, |e| {
        if !filter.matches(&e) {
            return;
        }
        if kind == TimeSeriesKind::Context && e.request_input == 0 {
            return;
        }
        let idx = points.partition_point(|p| p.start_ms <= e.ts_ms).saturating_sub(1);
        let Some(pt) = points.get_mut(idx) else { return };
        if e.ts_ms < pt.start_ms || e.ts_ms >= pt.end_ms {
            return;
        }
        pt.events += 1;
        match kind {
            TimeSeriesKind::Usage => {
                let tool = e.tool.as_str().to_owned();
                *pt.by_tool.entry(tool.clone()).or_insert(0) += e.tokens.total();
                let usd = cost_of(book, &e).as_ref().map(Cost::total).unwrap_or(0.0);
                *pt.cost_by_tool.entry(tool).or_insert(0.0) += usd;
            }
            TimeSeriesKind::Cache => {
                pt.prompt_tokens += e.tokens.input + e.tokens.cache_read + e.tokens.cache_write;
                pt.cache_read += e.tokens.cache_read;
            }
            TimeSeriesKind::Context => {
                ctx_sizes[idx].push(e.request_input);
            }
        }
    })?;

    if kind == TimeSeriesKind::Context {
        for (pt, sizes) in points.iter_mut().zip(ctx_sizes.iter_mut()) {
            if sizes.is_empty() {
                continue;
            }
            sizes.sort_unstable();
            pt.avg_context = Some(sizes.iter().sum::<u64>() as f64 / sizes.len() as f64);
            pt.p90_context = Some(nearest_rank_p90(sizes));
            pt.max_context = sizes.last().copied();
        }
    }

    Ok(TimeSeries { from_ms: aligned_from, to_ms: aligned_to, resolution, bucket_ms: resolution.bucket_ms(), points })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const DAY_MS: i64 = 86_400_000;

    #[test]
    fn a_running_period_compares_with_the_same_part_of_the_one_before() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let at = |d, h| tz.with_ymd_and_hms(2026, 10, d, h, 0, 0).unwrap().timestamp_millis();
        let today = period_range(Period::Today, &tz, at(2, 9), None);
        assert_eq!(today.previous_until(&tz, at(2, 9)), Range { from_ms: at(1, 0), to_ms: at(1, 9) });
        let week = period_range(Period::Days7, &tz, at(8, 9), None);
        assert_eq!(week.previous_until(&tz, at(8, 9)), Range { from_ms: tz.with_ymd_and_hms(2026, 9, 25, 0, 0, 0).unwrap().timestamp_millis(), to_ms: at(1, 9) });
        // a finished range keeps the whole period before it
        assert_eq!(today.previous_until(&tz, at(3, 9)), today.previous(&tz));
    }

    #[test]
    fn a_running_month_compares_with_the_same_days_of_the_calendar_month_before() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let day = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        let at = |m, d, h| tz.with_ymd_and_hms(2026, m, d, h, 0, 0).unwrap().timestamp_millis();
        let custom = |from, to| period_range(Period::Custom { from, to }, &tz, 0, None);
        let (november, october) = (custom(day(11, 1), day(11, 30)), custom(day(10, 1), day(10, 31)));
        assert_eq!(november.cut_like(october, &tz, at(11, 3, 9)), Range { from_ms: at(10, 1, 0), to_ms: at(10, 3, 9) });
        assert_eq!(november.cut_like(october, &tz, at(12, 2, 9)), october);
        // the 31st of a month runs into a shorter month before it no further than that month's end
        let (march, february) = (custom(day(3, 1), day(3, 31)), custom(day(2, 1), day(2, 28)));
        assert_eq!(march.cut_like(february, &tz, at(3, 31, 12)), february);
    }

    #[test]
    fn periods_are_local_calendar_days() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        // 2026-10-02 00:30 local == 2026-10-01 21:30 UTC
        let now = tz.with_ymd_and_hms(2026, 10, 2, 0, 30, 0).unwrap().timestamp_millis();
        let r = period_range(Period::Today, &tz, now, None);
        assert_eq!(r.from_ms, tz.with_ymd_and_hms(2026, 10, 2, 0, 0, 0).unwrap().timestamp_millis());
        assert_eq!(r.to_ms - r.from_ms, DAY_MS);
        let r7 = period_range(Period::Days7, &tz, now, None);
        assert_eq!((r7.to_ms - r7.from_ms) / DAY_MS, 7);
        let m1 = period_range(Period::Month1, &tz, now, None);
        assert_eq!(local_date(&tz, m1.from_ms).to_string(), "2026-09-03");
        let y1 = period_range(Period::Year1, &tz, now, None);
        assert_eq!(local_date(&tz, y1.from_ms).to_string(), "2025-10-03");
        let custom = period_range(
            Period::Custom { from: NaiveDate::from_ymd_opt(2026, 9, 5).unwrap(), to: NaiveDate::from_ymd_opt(2026, 9, 1).unwrap() },
            &tz,
            now,
            None,
        );
        assert_eq!((custom.to_ms - custom.from_ms) / DAY_MS, 5);
        assert_eq!(r.previous(&tz).to_ms, r.from_ms);
        assert_eq!(r.previous(&tz).to_ms - r.previous(&tz).from_ms, DAY_MS);
        // the 30-day period is 30 days at the end of a long month too
        let oct31 = tz.with_ymd_and_hms(2026, 10, 31, 12, 0, 0).unwrap().timestamp_millis();
        let m = period_range(Period::Month1, &tz, oct31, None);
        assert_eq!(local_date(&tz, m.from_ms).to_string(), "2026-10-02");
        assert_eq!((m.to_ms - m.from_ms) / DAY_MS, 30);
    }

    #[test]
    fn window_names_map_to_minutes() {
        assert_eq!(window_minutes("five_hour"), Some(300));
        assert_eq!(window_minutes("seven_day"), Some(10080));
        assert_eq!(window_minutes("90m"), Some(90));
        assert_eq!(window_minutes("so"), None);
        assert_eq!(window_minutes("-1m"), None);
        assert_eq!(window_minutes("0m"), None);
        assert_eq!(window_minutes(&format!("{}m", i64::MAX)), None);
    }

    const MIN: i64 = 60_000;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn rises_go_to_the_requests_behind_them_and_the_rest_outside_the_logs() {
        // two projects bring 0 → 8 %; half an hour later 8 → 20 % with no request from here
        let requests = [(10 * MIN, Some(1), 3.0), (12 * MIN, Some(2), 1.0)];
        let reads = [(5 * MIN, 0.0), (15 * MIN, 8.0), (50 * MIN, 9.0), (55 * MIN, 20.0)];
        let (parts, rest) = split_rises(&requests, &reads, 0).unwrap();
        assert!(close(parts[&Some(1)], 0.3) && close(parts[&Some(2)], 0.1));
        assert!(close(rest, 0.6));
        assert!(split_rises(&requests, &[(5 * MIN, 0.0)], 0).is_none());
        assert!(split_rises(&requests, &[], 0).is_none());
    }

    #[test]
    fn a_rise_read_minutes_late_still_goes_to_its_request() {
        let requests = [(10 * MIN, Some(1), 1.0)];
        let (parts, rest) = split_rises(&requests, &[(11 * MIN, 4.0), (18 * MIN, 6.0)], 0).unwrap();
        assert!(close(parts[&Some(1)], 1.0) && close(rest, 0.0));
        let (parts, rest) = split_rises(&requests, &[(11 * MIN, 4.0), (30 * MIN, 6.0)], 0).unwrap();
        assert!(close(parts[&Some(1)], 4.0 / 6.0) && close(rest, 2.0 / 6.0));
    }

    #[test]
    fn a_dip_is_ignored_and_a_granted_reset_counts_again_from_zero() {
        let requests = [(MIN, Some(1), 1.0), (20 * MIN, Some(2), 1.0)];
        let (parts, _) = split_rises(&requests, &[(2 * MIN, 10.0), (15 * MIN, 9.0), (21 * MIN, 12.0)], 0).unwrap();
        assert!(close(parts[&Some(1)], 10.0 / 12.0) && close(parts[&Some(2)], 2.0 / 12.0));

        let requests = [(5 * MIN, Some(1), 1.0), (18 * MIN, Some(2), 1.0), (35 * MIN, Some(2), 1.0)];
        let (parts, rest) = split_rises(&requests, &[(10 * MIN, 40.0), (20 * MIN, 2.0), (40 * MIN, 5.0)], 0).unwrap();
        assert!(!parts.contains_key(&Some(1)), "its use was reset");
        assert!(close(parts[&Some(2)], 1.0) && close(rest, 0.0));
    }

    #[test]
    fn time_series_switches_resolution_and_aggregates_context_cache_and_usage() {
        use crate::model::{Accuracy, Tokens, UsageEvent};
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let book = PriceBook::default_book();
        let at = |d, h, m| tz.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap().timestamp_millis();

        let mk = |id: &str, ts_ms: i64, req_in: u64, cache_read: u64| UsageEvent {
            key: id.into(),
            ts_ms,
            tool: Tool::ClaudeCode,
            client: Some("cli".into()),
            model: "claude-sonnet-4-5".into(),
            project_path: None,
            session_id: Some("s1".into()),
            tokens: Tokens { input: req_in.saturating_sub(cache_read), cache_read, cache_write: 0, cache_write_1h: 0, output: 100, reasoning: 0 },
            request_input: req_in,
            web_search_requests: 0,
            speed: None,
            service_tier: None,
            inference_geo: None,
            request_id: None,
            accuracy: Accuracy::Exact,
            source: "claude_code_jsonl".into(),
            branch: None,
            agent: None,
            thread_id: None,
            limit_reset: None,
            creator: None,
            turn: None,
            effort: None,
        };
        {
            let mut tx = store.transaction().unwrap();
            tx.upsert_events(&[
                mk("e1", at(15, 9, 10), 100_000, 80_000),
                mk("e2", at(15, 9, 20), 200_000, 180_000),
                mk("e3", at(15, 14, 5), 300_000, 270_000),
                mk("e4", at(16, 11, 30), 150_000, 120_000),
            ])
            .unwrap();
            tx.commit().unwrap();
        }

        // 2-day zoom (Dec 15 – Dec 16) resolves to 1h buckets (48 buckets)
        let two_days = Range { from_ms: at(15, 0, 0), to_ms: at(17, 0, 0) };
        let ctx = time_series(&store, &book, TimeSeriesKind::Context, two_days, &Filter::default(), &tz).unwrap();
        assert_eq!(ctx.resolution, TimeResolution::Hour1);
        assert_eq!(ctx.points.len(), 48);
        let h9 = ctx.points.iter().find(|p| p.start_ms == at(15, 9, 0)).unwrap();
        assert_eq!(h9.events, 2);
        assert_eq!(h9.avg_context, Some(150_000.0));
        assert_eq!(h9.p90_context, Some(200_000));
        assert_eq!(h9.max_context, Some(200_000));
        // quiet hour stays empty (None) rather than fake 0
        let h10 = ctx.points.iter().find(|p| p.start_ms == at(15, 10, 0)).unwrap();
        assert_eq!(h10.events, 0);
        assert_eq!(h10.avg_context, None);

        // 6-hour zoom resolves to 15m buckets and populates cache hit data accurately
        let six_hours = Range { from_ms: at(15, 9, 0), to_ms: at(15, 15, 0) };
        let cache = time_series(&store, &book, TimeSeriesKind::Cache, six_hours, &Filter::default(), &tz).unwrap();
        assert_eq!(cache.resolution, TimeResolution::Min15);
        assert_eq!(cache.points.len(), 24);
        let m0 = cache.points.iter().find(|p| p.start_ms == at(15, 9, 0)).unwrap();
        assert_eq!(m0.prompt_tokens, 100_000);
        assert_eq!(m0.cache_read, 80_000);
        let m15 = cache.points.iter().find(|p| p.start_ms == at(15, 9, 15)).unwrap();
        assert_eq!(m15.prompt_tokens, 200_000);
        assert_eq!(m15.cache_read, 180_000);

        // 30-minute zoom resolves to 1m buckets and populates per-tool usage tokens & cost
        let half_hour = Range { from_ms: at(15, 9, 0), to_ms: at(15, 9, 30) };
        let usage = time_series(&store, &book, TimeSeriesKind::Usage, half_hour, &Filter::default(), &tz).unwrap();
        assert_eq!(usage.resolution, TimeResolution::Min1);
        assert_eq!(usage.points.len(), 30);
        assert_eq!(usage.points[10].by_tool.get("claude_code"), Some(&100_100));
        assert_eq!(usage.points[20].by_tool.get("claude_code"), Some(&200_100));
        assert!(usage.points[10].cost_by_tool.get("claude_code").copied().unwrap_or(0.0) > 0.0);

        // 6-day zoom resolves to 6h buckets; 10-day zoom stays daily
        assert_eq!(TimeResolution::for_span(6 * DAY_MS), TimeResolution::Hours6);
        assert_eq!(TimeResolution::for_span(10 * DAY_MS), TimeResolution::Day);
        assert_eq!(TimeResolution::for_span(90 * MIN), TimeResolution::Min5);
    }

    #[test]
    fn report_includes_previous_series_heatmaps_and_project_details() {
        use crate::model::{Accuracy, Tokens, UsageEvent};
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let book = PriceBook::default_book();
        let at = |m, d, h| tz.with_ymd_and_hms(2026, m, d, h, 0, 0).unwrap().timestamp_millis();

        let mk = |id: &str, ts_ms: i64, tool: Tool, proj: &str, sess: &str, input: u64, cache_read: u64| UsageEvent {
            key: id.into(),
            ts_ms,
            tool,
            client: Some("cli".into()),
            model: "claude-sonnet-4-5".into(),
            project_path: Some(proj.into()),
            session_id: Some(sess.into()),
            tokens: Tokens { input, cache_read, cache_write: 0, cache_write_1h: 0, output: 100, reasoning: 0 },
            request_input: input + cache_read,
            web_search_requests: 0,
            speed: None,
            service_tier: None,
            inference_geo: None,
            request_id: None,
            accuracy: Accuracy::Exact,
            source: "test".into(),
            branch: None,
            agent: None,
            thread_id: None,
            limit_reset: None,
            creator: None,
            turn: None,
            effort: None,
        };
        {
            let mut tx = store.transaction().unwrap();
            tx.upsert_events(&[
                // Previous 7-day window (Dec 8..14): Dec 9 10:00
                mk("p1", at(12, 9, 10), Tool::ClaudeCode, "/work/alpha", "s0", 2_000, 1_000),
                // Current 7-day window (Dec 15..21): Dec 15 14:00 & Dec 17 09:00
                mk("c1", at(12, 15, 14), Tool::ClaudeCode, "/work/alpha", "s1", 1_000, 4_000),
                mk("c2", at(12, 17, 9), Tool::Codex, "/work/alpha", "s2", 500, 0),
                mk("c3", at(12, 17, 9), Tool::ClaudeCode, "/work/beta", "s3", 1_000, 2_000),
                // Earlier in the same calendar month (Dec 2), outside 7d window -> tests month_spent_usd for idle project
                mk("m1", at(12, 2, 11), Tool::ClaudeCode, "/work/gamma", "s4", 3_000, 0),
            ])
            .unwrap();
            tx.commit().unwrap();
        }

        let now = at(12, 21, 12);
        let range = period_range(Period::Days7, &tz, now, None);
        let rep = report(&store, &book, range, &Filter::default(), &tz, now).unwrap();

        // Previous series aligned 1-to-1 with daily (7 days), Dec 9 is index 1
        assert_eq!(rep.previous_series.len(), 7);
        assert_eq!(rep.previous_series[1].date, "2026-12-09");
        assert_eq!(rep.previous_series[1].tokens, 3_100);
        assert!(rep.previous_series[1].cost_usd > 0.0);
        assert_eq!(rep.previous_from_ms, at(12, 8, 0));

        // Cost & event heatmaps match Dec 17 09:00 (Thursday = index 3, hour 9 -> 2 requests)
        assert_eq!(rep.heatmap_events[3][9], 2);
        assert!(rep.heatmap_cost[3][9] > 0.0);

        // Project details include active days, sessions, tools, top models, and calendar-month spend
        let det = project_details(&store, &book, range, &Filter::default(), &tz, now).unwrap();
        assert_eq!(det.month, "2026-12-01");
        let projects = store.projects().unwrap();
        let id_of = |name: &str| projects.iter().find(|p| p.name == name).unwrap().id.to_string();
        let alpha = det.rows.iter().find(|r| r.key == id_of("alpha")).unwrap();
        assert_eq!((alpha.active_days, alpha.sessions, alpha.totals.events), (2, 2, 2));
        assert_eq!(alpha.by_tool.len(), 2);
        assert_eq!(alpha.top_models.len(), 1);
        assert!(alpha.month_spent_usd > alpha.totals.cost_usd, "includes Dec 9 spend from same calendar month");
        assert!(alpha.month_projected_usd.is_some());

        let gamma = det.rows.iter().find(|r| r.key == id_of("gamma")).unwrap();
        assert_eq!(gamma.totals.events, 0, "idle in 7d window");
        assert!(gamma.month_spent_usd > 0.0, "still included for monthly budget tracking");

        // Running Today range with yesterday usage only AFTER current hour yields empty previous_series
        let today_morning = at(12, 16, 8);
        let today_range = period_range(Period::Today, &tz, today_morning, None);
        let today_rep = report(&store, &book, today_range, &Filter::default(), &tz, today_morning).unwrap();
        assert!(today_rep.previous_series.is_empty(), "yesterday 14:00 is past today's 08:xx cutoff");

        // PreviousPoint preserves per-tool breakdown
        assert_eq!(rep.previous_series[1].by_tool.get("claude_code"), Some(&3_100));

        // shift_range_back_days preserves local calendar boundaries
        let shifted = shift_range_back_days(Range { from_ms: at(12, 15, 0), to_ms: at(12, 22, 0) }, 7, &tz);
        assert_eq!((shifted.from_ms, shifted.to_ms), (at(12, 8, 0), at(12, 15, 0)));
    }

    #[test]
    fn streaming_totals_acc_matches_cache_writers_and_limits_summary_matches_limits_view() {
        use crate::model::{Accuracy, LimitSnapshot, Provider, Tokens, UsageEvent};
        let tz = FixedOffset::east_opt(0).unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let book = PriceBook::default_book();
        let t0 = tz.with_ymd_and_hms(2026, 12, 20, 10, 0, 0).unwrap().timestamp_millis();
        let min = 60_000;

        let mk = |key: &str, ts_ms: i64, tool: Tool, model: &str, cache_read: u64, cache_write: u64| UsageEvent {
            key: key.into(),
            ts_ms,
            tool,
            client: Some("cli".into()),
            model: model.into(),
            project_path: Some("/work/app".into()),
            session_id: Some("s1".into()),
            tokens: Tokens { input: 1_000, cache_read, cache_write, cache_write_1h: 0, output: 100, reasoning: 0 },
            request_input: 1_000 + cache_read + cache_write,
            web_search_requests: 0,
            speed: None,
            service_tier: None,
            inference_geo: None,
            request_id: None,
            accuracy: Accuracy::Exact,
            source: "test".into(),
            branch: None,
            agent: None,
            thread_id: None,
            limit_reset: None,
            creator: None,
            turn: None,
            effort: None,
        };
        let snap = |ts_ms: i64, provider: Provider, tool: Tool, limit_id: &str, window: &str, used_pct: f64, resets_at: i64| LimitSnapshot {
            ts_ms,
            provider,
            tool,
            account: None,
            limit_id: limit_id.into(),
            window: window.into(),
            used_pct: Some(used_pct),
            resets_at: Some(resets_at),
            status: Some("ok".into()),
            plan: Some("pro".into()),
            source: "claude_usage".into(),
            accuracy: Accuracy::Exact,
        };

        {
            let mut tx = store.transaction().unwrap();
            tx.upsert_events(&[
                // Non-Anthropic model with a cache_read BEFORE a later event logs cache_write:
                // single-pass TotalsAcc must still credit the earlier cache_read once finished.
                mk("oc1", t0 + min, Tool::OpenCode, "gpt-5", 4_000, 0),
                mk("oc2", t0 + 2 * min, Tool::OpenCode, "gpt-5", 1_000, 500),
                // Non-Anthropic model with cache_read ONLY (no cache_write): must NOT count toward reuse.
                mk("cx1", t0 + 3 * min, Tool::Codex, "gpt-5.3-codex", 9_000, 0),
                // Claude event after the 5h snapshot to trigger `Behind` state.
                mk("cc1", t0 + 20 * min, Tool::ClaudeCode, "claude-sonnet-4-5", 2_000, 0),
            ])
            .unwrap();
            tx.insert_limits(&[
                // Claude 5h snapshot at t0 (will be Behind at now = t0 + 25m because cc1 ran at t0 + 20m)
                snap(t0, Provider::Anthropic, Tool::ClaudeCode, "", "five_hour", 40.0, (t0 + 4 * 3_600_000) / 1000),
                // Claude 7d snapshot at t0 + 22m (Fresh, full at 100% -> blocks five_hour!)
                snap(t0 + 22 * min, Provider::Anthropic, Tool::ClaudeCode, "", "seven_day", 100.0, (t0 + 5 * 86_400_000) / 1000),
                // Codex 5h snapshot already reset
                snap(t0 - 6 * 3_600_000, Provider::OpenAI, Tool::Codex, "codex", "five_hour", 80.0, (t0 - 3_600_000) / 1000),
            ])
            .unwrap();
            tx.commit().unwrap();
        }

        let range = Range { from_ms: t0, to_ms: t0 + 60 * min };
        let rep = report(&store, &book, range, &Filter::default(), &tz, t0 + 25 * min).unwrap();
        // Anthropic (2000) + OpenCode gpt-5 (4000 + 1000) = 7000; Codex (9000) excluded.
        assert_eq!(rep.totals.cache_read_with_writes, 7_000);
        assert_eq!(rep.totals.cache_write_with_reads, 500);
        let tot = totals_in(&store, &book, range, &Filter::default()).unwrap();
        assert_eq!(tot.cache_read_with_writes, 7_000);
        assert_eq!(tot.cache_write_with_reads, 500);

        let thresholds = [Threshold { provider: Provider::Google, window: "five_hour".into(), tokens: Some(10_000), cost_usd: None }];
        let now = t0 + 25 * min;
        let full = limits_view(&store, &book, now, &thresholds).unwrap();
        let summary = limits_summary(&store, &book, now, &thresholds).unwrap();
        assert_eq!(full.len(), summary.len());
        for (a, b) in full.iter().zip(&summary) {
            assert_eq!(a.provider, b.provider);
            assert_eq!(a.account, b.account);
            assert_eq!(a.active, b.active);
            assert_eq!(a.limit_id, b.limit_id);
            assert_eq!(a.window, b.window);
            assert_eq!(a.window_minutes, b.window_minutes);
            assert_eq!(a.used_pct, b.used_pct);
            assert_eq!(a.resets_at, b.resets_at);
            assert_eq!(a.observed_ms, b.observed_ms);
            assert_eq!(a.source, b.source);
            assert_eq!(a.status, b.status);
            assert_eq!(a.plan, b.plan);
            assert_eq!(a.accuracy, b.accuracy);
            assert_eq!(a.state, b.state);
            assert_eq!(a.window_start_ms, b.window_start_ms);
            assert_eq!(a.local_usage, b.local_usage);
            assert_eq!(
                a.forecast.as_ref().map(|f| (f.kind, f.fills_at_ms, f.at_reset_pct)),
                b.forecast.as_ref().map(|f| (f.kind, f.fills_at_ms, f.at_reset_pct))
            );
            assert_eq!(a.blocked, b.blocked);
            assert!(b.projects.is_empty());
            assert!(b.unlogged_pct.is_none());
        }
        let claude_5h = summary.iter().find(|v| v.provider == Provider::Anthropic && v.window == "five_hour").unwrap();
        assert_eq!(claude_5h.state, LimitState::Behind);
        assert!(claude_5h.blocked);
    }
}

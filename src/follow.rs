//! Following by polling: `v1` has no streaming.

use std::collections::HashSet;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use crate::api::Client;
use crate::api::endpoints::{CursorPage, LOG_LINES_PER_PAGE};
use crate::api::models::{Deployment, view};
use crate::error::Result;

/// Status and build log: 60 of the token's 120 requests per minute.
pub const LOG_INTERVAL: Duration = Duration::from_secs(2);
/// Status, events, and build log: also 60 per minute.
pub const DEPLOY_INTERVAL: Duration = Duration::from_secs(3);
/// Runtime log search has its own limit of 30 per minute, shared with the
/// Console.
pub const RUNTIME_INTERVAL: Duration = Duration::from_secs(5);

/// Pages read per tail and tick, so a long log cannot keep the status waiting.
const MAX_PAGES_PER_TICK: usize = 5;

/// Nodes send log lines in batches, so a line can arrive after newer ones. Each
/// poll looks this far back and drops what was already shown.
const RUNTIME_OVERLAP: SignedDuration = SignedDuration::from_secs(60);

/// A place in an oldest-first list that keeps growing, read as the contract
/// describes: poll the last page again with the cursor that opened it, and skip
/// every `sequence` already seen.
#[derive(Default)]
struct Tail {
    cursor: Option<String>,
    last_sequence: Option<i64>,
}

impl Tail {
    /// Emits what is new. With `max_pages`, more may be waiting.
    fn read(
        &mut self,
        max_pages: Option<usize>,
        fetch: impl Fn(Option<&str>) -> Result<CursorPage>,
        mut emit: impl FnMut(&Value) -> Result<()>,
    ) -> Result<()> {
        let mut pages = 0;
        loop {
            let page = fetch(self.cursor.as_deref())?;
            for item in &page.items {
                let sequence = item["sequence"].as_i64();
                if sequence.is_some() && sequence <= self.last_sequence {
                    continue;
                }
                emit(item)?;
                self.last_sequence = sequence.or(self.last_sequence);
            }
            pages += 1;
            match page.next_cursor {
                Some(next) if self.cursor.as_ref() != Some(&next) => self.cursor = Some(next),
                _ => return Ok(()),
            }
            if max_pages.is_some_and(|max| pages >= max) {
                return Ok(());
            }
        }
    }
}

pub enum Progress<'a> {
    Status(&'a Deployment),
    Event(&'a Value),
    Log(&'a Value),
    /// The token may not read logs; following goes on without them.
    LogsUnavailable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LogAccess {
    None,
    /// Shown when the token allows it.
    Optional,
    Required,
}

pub struct DeploymentFollow<'a> {
    pub project: &'a str,
    pub deployment: &'a str,
    pub process: Option<&'a str>,
    pub events: bool,
    pub logs: LogAccess,
    pub interval: Duration,
}

impl DeploymentFollow<'_> {
    /// Reports progress until the deployment is finished; returns its last
    /// state.
    ///
    /// The status is read before the events and the log, so the round that sees
    /// the final status is also the one that collects the last lines.
    pub fn run(
        mut self,
        client: &Client<'_>,
        on: &mut dyn FnMut(Progress<'_>) -> Result<()>,
    ) -> Result<Value> {
        let mut events = Tail::default();
        let mut logs = Tail::default();
        loop {
            let current = client.deployment(self.project, self.deployment)?;
            let deployment: Deployment = view(&current)?;
            on(Progress::Status(&deployment))?;

            let finished = deployment.is_finished();
            let max_pages = (!finished).then_some(MAX_PAGES_PER_TICK);
            if self.events {
                events.read(
                    max_pages,
                    |cursor| client.deployment_events(self.project, self.deployment, cursor),
                    |event| on(Progress::Event(event)),
                )?;
            }
            if self.logs != LogAccess::None {
                let outcome = logs.read(
                    max_pages,
                    |cursor| {
                        client.deployment_logs(
                            self.project,
                            self.deployment,
                            build_log_filter("asc", LOG_LINES_PER_PAGE, self.process),
                            cursor,
                        )
                    },
                    |line| on(Progress::Log(line)),
                );
                match outcome {
                    Err(error)
                        if self.logs == LogAccess::Optional && error.http_status == Some(403) =>
                    {
                        self.logs = LogAccess::None;
                        on(Progress::LogsUnavailable)?;
                    }
                    outcome => outcome?,
                }
            }
            if finished {
                return Ok(current);
            }
            client.clock().sleep(self.interval);
        }
    }
}

pub fn build_log_filter(
    order: &str,
    per_page: usize,
    process: Option<&str>,
) -> Vec<(&'static str, String)> {
    let mut filter = vec![
        ("order", order.to_owned()),
        ("per_page", per_page.to_string()),
    ];
    filter.extend(process.map(|process| ("process", process.to_owned())));
    filter
}

/// Reads newest-first pages until `limit` lines are there; returns them oldest
/// first, and whether older ones were left out.
pub fn newest(
    limit: usize,
    fetch: impl Fn(usize, Option<&str>) -> Result<CursorPage>,
) -> Result<(Vec<Value>, bool, Value)> {
    let per_page = limit.min(LOG_LINES_PER_PAGE);
    let mut lines = Vec::new();
    let mut cursor: Option<String> = None;
    let mut first_meta = None;
    let more = loop {
        let page = fetch(per_page, cursor.as_deref())?;
        first_meta.get_or_insert(page.meta);
        lines.extend(page.items);
        if lines.len() >= limit {
            break lines.len() > limit || page.next_cursor.is_some();
        }
        if page.next_cursor.is_none() || page.next_cursor == cursor {
            break false;
        }
        cursor = page.next_cursor;
    };
    lines.truncate(limit);
    lines.reverse();
    Ok((lines, more, first_meta.unwrap_or_default()))
}

/// Following the runtime log search, which only reads newest first.
///
/// Every poll asks for a window that starts a little before the previous one
/// ended, by the server's clock (`meta.window.until`), and shows the IDs it has
/// not seen.
pub struct RuntimeFollow {
    seen: HashSet<i64>,
    /// IDs grow as lines are stored. Lines up to this one existed before the
    /// follow began and were shown, or left out by the line limit.
    baseline: i64,
    window_end: Timestamp,
}

pub struct RuntimeBatch {
    pub lines: Vec<Value>,
    /// More lines arrived than one poll reads; the oldest are missing.
    pub skipped: bool,
}

impl RuntimeFollow {
    pub fn start(shown: &[Value], meta: &Value, now: Timestamp) -> Self {
        let ids = shown.iter().filter_map(|line| line["id"].as_i64());
        Self {
            baseline: ids.clone().max().unwrap_or_default(),
            seen: ids.collect(),
            window_end: window_end(meta).unwrap_or(now),
        }
    }

    pub fn poll(
        &mut self,
        fetch: impl Fn(String, Option<&str>) -> Result<CursorPage>,
    ) -> Result<RuntimeBatch> {
        let since = (self.window_end - RUNTIME_OVERLAP).to_string();
        let mut cursor: Option<String> = None;
        let mut found = Vec::new();
        let mut in_window = HashSet::new();
        let mut next_end = None;
        let mut skipped = false;
        for page_number in 1..=MAX_PAGES_PER_TICK {
            let page = fetch(since.clone(), cursor.as_deref())?;
            next_end = next_end.or_else(|| window_end(&page.meta));
            for line in page.items {
                let Some(id) = line["id"].as_i64() else {
                    continue;
                };
                in_window.insert(id);
                if id > self.baseline && !self.seen.contains(&id) {
                    found.push(line);
                }
            }
            if page.next_cursor.is_none() || page.next_cursor == cursor {
                break;
            }
            cursor = page.next_cursor;
            skipped = page_number == MAX_PAGES_PER_TICK;
        }
        if skipped {
            self.seen.extend(in_window);
        } else {
            // The window only moves forward: what it no longer holds cannot
            // come back.
            self.seen = in_window;
        }
        if let Some(end) = next_end {
            self.window_end = end;
        }
        found.sort_by_cached_key(|line| {
            let at = line["recorded_at"].as_str().map(str::parse::<Timestamp>);
            (at.and_then(|at| at.ok()), line["id"].as_i64())
        });
        Ok(RuntimeBatch {
            lines: found,
            skipped,
        })
    }
}

fn window_end(meta: &Value) -> Option<Timestamp> {
    meta["window"]["until"].as_str()?.parse().ok()
}

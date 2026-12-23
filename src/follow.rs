//! Following by polling: `v1` has no streaming.

use std::collections::HashSet;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use crate::api::Client;
use crate::api::endpoints::{CursorPage, LOG_LINES_PER_PAGE};
use crate::api::models::{Deployment, view};
use crate::error::{CliError, Result};

/// Status and build log: 60 of the token's 120 requests per minute.
pub const LOG_INTERVAL: Duration = Duration::from_secs(2);
/// Status, events, and build log: also 60 per minute.
pub const DEPLOY_INTERVAL: Duration = Duration::from_secs(3);
/// Runtime log search has its own limit of 30 per minute, shared with the
/// Console.
pub const RUNTIME_INTERVAL: Duration = Duration::from_secs(5);

/// How long a follow outlasts a server or network that does not answer, such as
/// an API restart in the middle of a deployment. This comes on top of the
/// retries of each request.
pub const PATIENCE_MINUTES: i64 = 5;

/// Pages read per tail and tick, so a long log cannot keep the status waiting.
const MAX_PAGES_PER_TICK: usize = 5;

/// Nodes send log lines in batches, so a line can arrive after newer ones. Each
/// poll looks this far back and drops what was already shown.
const RUNTIME_OVERLAP: SignedDuration = SignedDuration::from_secs(60);

/// Decides whether a follow goes on after a failed round.
#[derive(Default)]
pub struct Patience {
    failing_since: Option<Timestamp>,
}

pub enum Outage {
    /// The first failed round after a good one.
    Started,
    Continues,
}

impl Patience {
    pub fn recovered(&mut self) {
        self.failing_since = None;
    }

    /// Hands the error back when it is final, or has lasted too long.
    pub fn endure(&mut self, error: CliError, now: Timestamp) -> Result<Outage> {
        if !error.transient {
            return Err(error);
        }
        let Some(since) = self.failing_since else {
            self.failing_since = Some(now);
            return Ok(Outage::Started);
        };
        if now.duration_since(since) > SignedDuration::from_mins(PATIENCE_MINUTES) {
            Err(error)
        } else {
            Ok(Outage::Continues)
        }
    }
}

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
    /// The deployment is finished, but its last events or log lines could not be
    /// read.
    Incomplete,
    /// The server stopped answering; following waits for it.
    Reconnecting,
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
    /// Leave out what the running app prints.
    pub build_only: bool,
    pub events: bool,
    pub logs: LogAccess,
    pub interval: Duration,
}

impl DeploymentFollow<'_> {
    /// Reports progress until the deployment is finished; returns its last
    /// state.
    pub fn run(
        mut self,
        client: &Client<'_>,
        on: &mut dyn FnMut(Progress<'_>) -> Result<()>,
    ) -> Result<Value> {
        let mut events = Tail::default();
        let mut logs = Tail::default();
        let mut patience = Patience::default();
        loop {
            // A round that fails halfway is repeated whole: the tails remember
            // what they already showed.
            match self.round(client, &mut events, &mut logs, on) {
                Ok(Some(last)) => return Ok(last),
                Ok(None) => patience.recovered(),
                Err(error) => {
                    if let Outage::Started = patience.endure(error, client.clock().now())? {
                        on(Progress::Reconnecting)?;
                    }
                }
            }
            client.clock().sleep(self.interval);
        }
    }

    /// One poll; returns the deployment once it is finished.
    ///
    /// The status is read before the events and the log, so the round that sees
    /// the final status is also the one that collects the last lines.
    fn round(
        &mut self,
        client: &Client<'_>,
        events: &mut Tail,
        logs: &mut Tail,
        on: &mut dyn FnMut(Progress<'_>) -> Result<()>,
    ) -> Result<Option<Value>> {
        let current = client.deployment(self.project, self.deployment)?;
        let deployment: Deployment = view(&current)?;
        on(Progress::Status(&deployment))?;

        let finished = deployment.is_finished();
        let max_pages = (!finished).then_some(MAX_PAGES_PER_TICK);
        match self.read_tails(client, events, logs, max_pages, on) {
            // The result is known; a broken log endpoint must not hide it.
            Err(error) if finished && error.transient && self.logs != LogAccess::Required => {
                on(Progress::Incomplete)?;
            }
            outcome => outcome?,
        }
        Ok(finished.then_some(current))
    }

    fn read_tails(
        &mut self,
        client: &Client<'_>,
        events: &mut Tail,
        logs: &mut Tail,
        max_pages: Option<usize>,
        on: &mut dyn FnMut(Progress<'_>) -> Result<()>,
    ) -> Result<()> {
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
                        deployment_log_filter(
                            "asc",
                            LOG_LINES_PER_PAGE,
                            self.process,
                            self.build_only,
                        ),
                        cursor,
                    )
                },
                |line| {
                    if self.build_only && !is_build_line(line) {
                        return Ok(());
                    }
                    on(Progress::Log(line))
                },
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
        Ok(())
    }
}

/// What the agent puts in front of every line a running container prints.
const RUNTIME_PREFIX: &str = "[runtime] ";

/// Whether the app itself printed the line, not the agent or the build.
pub fn is_app_line(line: &Value) -> bool {
    line["message"]
        .as_str()
        .is_some_and(|message| message.starts_with(RUNTIME_PREFIX))
}

/// Whether a line of a deployment's log is about building it. The API sorts
/// that out itself when asked for `source=build`; an older one ignores the
/// parameter and sends the output of the app and its jobs along.
pub fn is_build_line(line: &Value) -> bool {
    line["process"].is_null() && !is_app_line(line)
}

/// The API's name for lines of scheduled and one-off runs, which only a
/// deployment that started can have.
const JOB_PROCESS: &str = "job";

/// What the app of a failed deployment printed before its container was removed,
/// oldest first; `source=build` leaves it out.
///
/// The agent sends at most the last 100 lines of a failed start, right before
/// the deployment ends, so the newest page has them all. It is also the bound
/// for a deployment that failed after its app had been running.
pub fn failed_app_output(
    client: &Client<'_>,
    project: &str,
    deployment: &str,
    process: Option<&str>,
) -> Result<Vec<Value>> {
    let filter = deployment_log_filter("desc", LOG_LINES_PER_PAGE, process, false);
    let newest = client.deployment_logs(project, deployment, filter, None)?;
    Ok(newest
        .items
        .into_iter()
        .rev()
        .filter(|line| !is_build_line(line) && line["process"] != JOB_PROCESS)
        .collect())
}

pub fn deployment_log_filter(
    order: &str,
    per_page: usize,
    process: Option<&str>,
    build_only: bool,
) -> Vec<(&'static str, String)> {
    let mut filter = vec![
        ("order", order.to_owned()),
        ("per_page", per_page.to_string()),
    ];
    filter.extend(process.map(|process| ("process", process.to_owned())));
    if build_only {
        filter.push(("source", "build".to_owned()));
    }
    filter
}

/// Reads newest-first pages until `limit` lines that `keep` accepts are there;
/// returns them oldest first, and whether older ones were left out.
pub fn newest(
    limit: usize,
    per_page: usize,
    keep: impl Fn(&Value) -> bool,
    fetch: impl Fn(usize, Option<&str>) -> Result<CursorPage>,
) -> Result<(Vec<Value>, bool, Value)> {
    let mut lines = Vec::new();
    let mut cursor: Option<String> = None;
    let mut first_meta = None;
    let more = loop {
        let page = fetch(per_page, cursor.as_deref())?;
        first_meta.get_or_insert(page.meta);
        lines.extend(page.items.into_iter().filter(&keep));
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
    /// Where the first search began; the overlap must not reach past it.
    floor: Option<Timestamp>,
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
            floor: window_time(meta, "since"),
            window_end: window_time(meta, "until").unwrap_or(now),
        }
    }

    pub fn poll(
        &mut self,
        fetch: impl Fn(String, Option<&str>) -> Result<CursorPage>,
    ) -> Result<RuntimeBatch> {
        let overlap = self.window_end - RUNTIME_OVERLAP;
        let since = self
            .floor
            .map_or(overlap, |floor| floor.max(overlap))
            .to_string();
        let mut cursor: Option<String> = None;
        let mut found = Vec::new();
        let mut in_window = HashSet::new();
        let mut next_end = None;
        let mut skipped = false;
        for page_number in 1..=MAX_PAGES_PER_TICK {
            let page = fetch(since.clone(), cursor.as_deref())?;
            next_end = next_end.or_else(|| window_time(&page.meta, "until"));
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

fn window_time(meta: &Value, edge: &str) -> Option<Timestamp> {
    meta["window"][edge].as_str()?.parse().ok()
}

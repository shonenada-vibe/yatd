use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeZone, Utc};

use crate::models::{Horizon, Priority, Project, ProjectKind, Repeat, TaskDate, TaskStatus, TodoTask};

pub struct QuickAdd;

impl QuickAdd {
    /// Parses quick-add text into a draft `TodoTask`.
    ///
    /// Supported tokens:
    /// - `@HH:mm` or `@HH:mm-HH:mm`: time block today
    /// - `^HH:mm`: planned start today
    /// - `!h` / `!m` / `!l` (or `!1` / `!2` / `!3`): priority
    /// - `*daily` / `*weekdays`: repeat
    /// - `~`: no date (someday / unscheduled)
    /// - `+lt` / `+long`: Long-term horizon (default is Daily)
    /// - `#g`: Global list; `#p`: Personal list; `#name`: matching project
    /// - `>ID`: parent task ID (links a Daily task to a Long-term task)
    /// - `?open` / `?ready` / `?started` / `?blocked` / `?review`: initial status
    pub fn parse(text: &str, today: NaiveDate, projects: &[Project]) -> Option<TodoTask> {
        let mut project_id: Option<String> = None;
        let mut words: Vec<String> = Vec::new();
        let mut date: Option<TaskDate> = Some(TaskDate::all_day_local(today));
        let mut no_date_explicit = false;
        let mut priority: Option<Priority> = None;
        let mut repeat: Option<Repeat> = None;
        let mut planned_start: Option<DateTime<Utc>> = None;
        let mut horizon = Horizon::Daily;
        let mut status = TaskStatus::Open;
        let mut parent_id: Option<String> = None;

        for token in text.split_whitespace() {
            if let Some(rest) = token.strip_prefix('@') {
                if let Some(block) = parse_time_block(rest, today) {
                    date = Some(block);
                    continue;
                }
            } else if let Some(rest) = token.strip_prefix('^') {
                if let Some(t) = parse_time_on_day(rest, today) {
                    planned_start = Some(t);
                    continue;
                }
            } else if token.starts_with('!') && token.chars().count() == 2 {
                if let Some(c) = token.chars().nth(1) {
                    if let Some(p) = priority_code(c) {
                        priority = Some(p);
                        continue;
                    }
                }
            } else if let Some(rest) = token.strip_prefix('*') {
                let lower = rest.to_ascii_lowercase();
                if lower == "daily" {
                    repeat = Some(Repeat::Daily);
                    continue;
                } else if lower == "weekdays" {
                    repeat = Some(Repeat::Weekdays);
                    continue;
                }
            } else if token == "~" {
                date = None;
                no_date_explicit = true;
                continue;
            } else if token.eq_ignore_ascii_case("+lt") || token.eq_ignore_ascii_case("+long") || token.eq_ignore_ascii_case("+long-term") {
                horizon = Horizon::LongTerm;
                if !no_date_explicit && planned_start.is_none() {
                    // Long-term tasks default to undated unless a date/time was explicitly specified.
                    date = None;
                }
                continue;
            } else if let Some(rest) = token.strip_prefix('#') {
                if !rest.is_empty() {
                    if let Some(p) = match_project(rest, projects) {
                        project_id = Some(p.data_source_id.clone());
                        continue;
                    }
                }
            } else if let Some(rest) = token.strip_prefix('>') {
                if !rest.is_empty() {
                    parent_id = Some(rest.to_string());
                    continue;
                }
            } else if let Some(rest) = token.strip_prefix('?') {
                if let Some(st) = TaskStatus::from_str_opt(rest) {
                    status = st;
                    continue;
                }
            }

            words.push(token.to_string());
        }

        let title = words.join(" ");
        if title.is_empty() {
            return None;
        }

        let mut task = TodoTask::new_draft(title);
        task.date = date;
        task.priority = priority;
        task.repeat = repeat;
        task.planned_start = planned_start;
        task.project_id = project_id;
        task.horizon = horizon;
        task.status = status;
        task.parent_id = parent_id;
        if status == TaskStatus::Done {
            task.done = true;
        }
        Some(task)
    }
}

fn match_project<'a>(prefix: &str, projects: &'a [Project]) -> Option<&'a Project> {
    let key = |s: &str| s.to_ascii_lowercase().replace(' ', "");
    let p = key(prefix);
    if p == "g" || p == "global" {
        if let Some(found) = projects.iter().find(|pr| pr.kind == ProjectKind::Global) {
            return Some(found);
        }
    }
    if p == "p" || p == "personal" {
        if let Some(found) = projects.iter().find(|pr| pr.kind == ProjectKind::Personal) {
            return Some(found);
        }
    }
    projects
        .iter()
        .find(|pr| {
            pr.short_key
                .as_deref()
                .map(|sk| key(sk) == p)
                .unwrap_or(false)
                || key(&pr.name) == p
        })
        .or_else(|| {
            projects.iter().find(|pr| {
                pr.short_key
                    .as_deref()
                    .map(|sk| key(sk).starts_with(&p))
                    .unwrap_or(false)
                    || key(&pr.name).starts_with(&p)
            })
        })
}

fn priority_code(c: char) -> Option<Priority> {
    match c.to_ascii_lowercase() {
        'h' | '1' => Some(Priority::High),
        'm' | '2' => Some(Priority::Medium),
        'l' | '3' => Some(Priority::Low),
        _ => None,
    }
}

fn parse_time_block(s: &str, day: NaiveDate) -> Option<TaskDate> {
    if let Some((a, b)) = s.split_once('-') {
        let start = parse_time_on_day(a, day)?;
        let end = parse_time_on_day(b, day)?;
        Some(TaskDate::timed(start, Some(end)))
    } else {
        let start = parse_time_on_day(s, day)?;
        Some(TaskDate::timed(start, None))
    }
}

fn parse_time_on_day(s: &str, day: NaiveDate) -> Option<DateTime<Utc>> {
    let (h_str, m_str) = match s.split_once(':') {
        Some((h, m)) => (h, m),
        None => (s, "0"),
    };
    let h: u32 = h_str.parse().ok()?;
    let m: u32 = m_str.parse().ok()?;
    if h >= 24 || m >= 60 {
        return None;
    }
    let naive = day.and_time(NaiveTime::from_hms_opt(h, m, 0)?);
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.with_timezone(&Utc))
}

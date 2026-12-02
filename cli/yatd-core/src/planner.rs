use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};

use crate::models::{Horizon, Project, Repeat, ScheduleRule, TaskChange, TaskDate, TaskStatus, TodoTask};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bucket {
    NeedsAttention = 0,
    InProgress = 1,
    Now = 2,
    Overdue = 3,
    Today = 4,
    Later = 5,
    Someday = 6,
}

#[derive(Debug, Clone)]
pub struct Planner {
    pub lead_time_secs: i64,
    pub day_start_hour: i32,
}

impl Default for Planner {
    fn default() -> Self {
        Self {
            lead_time_secs: 3600,
            day_start_hour: 4,
        }
    }
}

impl Planner {
    pub fn new(day_start_hour: i32) -> Self {
        Self {
            lead_time_secs: 3600,
            day_start_hour,
        }
    }

    /// Local midnight of the logical day containing `now` (shifted back by `day_start_hour`).
    pub fn today_date(&self, now: DateTime<Utc>) -> NaiveDate {
        let shifted = now.with_timezone(&Local) - Duration::hours(self.day_start_hour as i64);
        shifted.date_naive()
    }

    pub fn day_start(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        local_midnight(self.today_date(now))
    }

    pub fn day_end(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        local_midnight(self.today_date(now) + Duration::days(1))
    }

    pub fn bucket(&self, task: &TodoTask, now: DateTime<Utc>) -> Option<Bucket> {
        if task.done || task.status == TaskStatus::Done {
            return None;
        }
        if task.status.needs_attention() {
            return Some(Bucket::NeedsAttention);
        }
        if task.is_running(now) || task.status == TaskStatus::Started {
            return Some(Bucket::InProgress);
        }

        let start = self.day_start(now);
        let end = self.day_end(now);

        if let Some(ref date) = task.date {
            if date.has_time {
                if date.start >= end {
                    return None;
                }
                if date.start < start {
                    return Some(Bucket::Overdue);
                }
                return Some(
                    if (date.start - now).num_seconds() <= self.lead_time_secs {
                        Bucket::Now
                    } else {
                        Bucket::Later
                    },
                );
            }
        }

        let day_date = task
            .date
            .as_ref()
            .map(|d| d.start)
            .or(task.planned_start);

        let Some(day_dt) = day_date else {
            return Some(Bucket::Someday);
        };

        let day_local = local_midnight(day_dt.with_timezone(&Local).date_naive());
        if day_local >= end {
            return None;
        }
        if day_local < start {
            return Some(Bucket::Overdue);
        }

        if let Some(planned) = self.scheduled_start(task, now) {
            return Some(if (planned - now).num_seconds() <= self.lead_time_secs {
                Bucket::Now
            } else {
                Bucket::Later
            });
        }

        Some(Bucket::Today)
    }

    pub fn scheduled_start(&self, task: &TodoTask, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        if let Some(ref date) = task.date {
            if date.has_time {
                return Some(date.start);
            }
        }
        let planned = task.planned_start?;
        if planned >= self.day_start(now) && planned < self.day_end(now) {
            Some(planned)
        } else {
            None
        }
    }

    /// Ranks daily tasks for today, matching Swift `Planner.ranked` + `NeedsAttention` first.
    pub fn ranked_daily<'a>(&self, tasks: &'a [TodoTask], now: DateTime<Utc>) -> Vec<&'a TodoTask> {
        let mut with_bucket: Vec<(&TodoTask, Bucket)> = tasks
            .iter()
            .filter(|t| t.horizon == Horizon::Daily)
            .filter_map(|t| self.bucket(t, now).map(|b| (t, b)))
            .collect();

        with_bucket.sort_by(|(a, ba), (b, bb)| {
            if ba != bb {
                return ba.cmp(bb);
            }
            if *ba == Bucket::InProgress {
                let sa = a.started_at.unwrap_or(a.created_time);
                let sb = b.started_at.unwrap_or(b.created_time);
                return sa.cmp(&sb);
            }
            if *ba == Bucket::Now || *ba == Bucket::Later {
                if let (Some(sa), Some(sb)) = (self.scheduled_start(a, now), self.scheduled_start(b, now)) {
                    if sa != sb {
                        return sa.cmp(&sb);
                    }
                }
            }
            let pa = a.priority.map(|p| p.rank()).unwrap_or(2);
            let pb = b.priority.map(|p| p.rank()).unwrap_or(2);
            if pa != pb {
                return pa.cmp(&pb);
            }
            let oa = a.order.unwrap_or(f64::MAX);
            let ob = b.order.unwrap_or(f64::MAX);
            if oa != ob {
                return oa.partial_cmp(&ob).unwrap_or(std::cmp::Ordering::Equal);
            }
            a.created_time.cmp(&b.created_time)
        });

        with_bucket.into_iter().map(|(t, _)| t).collect()
    }

    /// Sorts long-term tasks by status (`Started` -> `Blocked/Review` -> `Ready` -> `Open`),
    /// then due date, then priority, then order/created_time.
    pub fn ranked_long_term<'a>(&self, tasks: &'a [TodoTask]) -> Vec<&'a TodoTask> {
        let mut list: Vec<&TodoTask> = tasks
            .iter()
            .filter(|t| !t.done && t.status != TaskStatus::Done && t.horizon == Horizon::LongTerm)
            .collect();

        list.sort_by(|a, b| {
            let sa = long_term_status_rank(a.status);
            let sb = long_term_status_rank(b.status);
            if sa != sb {
                return sa.cmp(&sb);
            }
            match (a.date.as_ref().map(|d| d.start), b.date.as_ref().map(|d| d.start)) {
                (Some(da), Some(db)) if da != db => return da.cmp(&db),
                (Some(_), None) => return std::cmp::Ordering::Less,
                (None, Some(_)) => return std::cmp::Ordering::Greater,
                _ => {}
            }
            let pa = a.priority.map(|p| p.rank()).unwrap_or(2);
            let pb = b.priority.map(|p| p.rank()).unwrap_or(2);
            if pa != pb {
                return pa.cmp(&pb);
            }
            let oa = a.order.unwrap_or(f64::MAX);
            let ob = b.order.unwrap_or(f64::MAX);
            if oa != ob {
                return oa.partial_cmp(&ob).unwrap_or(std::cmp::Ordering::Equal);
            }
            a.created_time.cmp(&b.created_time)
        });

        list
    }

    /// Computes `(done_children, total_children)` for each parent long-term task ID.
    pub fn child_progress(&self, tasks: &[TodoTask]) -> HashMap<String, (usize, usize)> {
        let mut map: HashMap<String, (usize, usize)> = HashMap::new();
        for task in tasks {
            if let Some(ref pid) = task.parent_id {
                let entry = map.entry(pid.clone()).or_insert((0, 0));
                entry.1 += 1;
                if task.done || task.status == TaskStatus::Done {
                    entry.0 += 1;
                }
            }
        }
        map
    }

    /// Unfinished 1-day tasks from before today (excluding recurring tasks that auto-rollover).
    pub fn overdue_daily<'a>(&self, tasks: &'a [TodoTask], now: DateTime<Utc>) -> Vec<&'a TodoTask> {
        tasks
            .iter()
            .filter(|t| {
                t.horizon == Horizon::Daily
                    && t.repeat.is_none()
                    && self.bucket(t, now) == Some(Bucket::Overdue)
            })
            .collect()
    }

    pub fn next_occurrence(date: DateTime<Utc>, rule: Repeat) -> DateTime<Utc> {
        let mut next = date + Duration::days(1);
        if rule == Repeat::Weekdays {
            while matches!(
                next.with_timezone(&Local).weekday(),
                Weekday::Sat | Weekday::Sun
            ) {
                next += Duration::days(1);
            }
        }
        next
    }

    pub fn moved(date: &TaskDate, onto_or_after: DateTime<Utc>, rule: Repeat) -> TaskDate {
        let target_day = onto_or_after.with_timezone(&Local).date_naive();
        let mut start = date.start;
        while start.with_timezone(&Local).date_naive() < target_day {
            start = Self::next_occurrence(start, rule);
        }
        let shift = start - date.start;
        TaskDate {
            start,
            end: date.end.map(|e| e + shift),
            has_time: date.has_time,
        }
    }

    pub fn next_instance(&self, task: &TodoTask, now: DateTime<Utc>) -> Option<TodoTask> {
        let rule = task.repeat?;
        let today = self.day_start(now);
        let base = task
            .date
            .clone()
            .unwrap_or_else(|| TaskDate::all_day_local(self.today_date(now)));
        let base_day = local_midnight(base.start.with_timezone(&Local).date_naive());
        let from = base_day.max(today);
        let target = from + Duration::days(1);
        let moved_date = Self::moved(&base, target, rule);

        let mut next = task.clone();
        next.id = String::new();
        next.done = false;
        next.status = TaskStatus::Open;
        next.started_at = None;
        next.finished_at = None;
        next.planned_start = task
            .planned_start
            .map(|p| same_time_on(p, moved_date.start));
        next.date = Some(moved_date);
        Some(next)
    }

    pub fn already_scheduled(&self, next: &TodoTask, existing: &[TodoTask]) -> bool {
        existing.iter().any(|t| is_same_occurrence(t, next))
    }

    pub fn duplicates<'a>(&self, tasks: &'a [TodoTask]) -> Vec<&'a TodoTask> {
        let mut sorted: Vec<&TodoTask> = tasks.iter().collect();
        sorted.sort_by(|a, b| a.created_time.cmp(&b.created_time));
        let mut kept: Vec<&TodoTask> = Vec::new();
        let mut extra: Vec<&TodoTask> = Vec::new();
        for task in sorted {
            if !task.done
                && task.repeat.is_some()
                && kept.iter().any(|k| is_same_occurrence(k, task))
            {
                extra.push(task);
            } else {
                kept.push(task);
            }
        }
        extra
    }

    pub fn rollovers(&self, tasks: &[TodoTask], now: DateTime<Utc>) -> Vec<(TodoTask, TaskDate)> {
        let start = self.day_start(now);
        let start_day = self.today_date(now);
        tasks
            .iter()
            .filter_map(|t| {
                let rule = t.repeat?;
                let d = t.date.as_ref()?;
                if t.done {
                    return None;
                }
                let d_day = d.start.with_timezone(&Local).date_naive();
                if d_day < start_day {
                    Some((t.clone(), Self::moved(d, start, rule)))
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn rollover_changes(&self, task: &TodoTask, new_date: TaskDate) -> Vec<TaskChange> {
        let new_start = new_date.start;
        let mut changes = vec![TaskChange::Date(Some(new_date))];
        if let Some(planned) = task.planned_start {
            changes.push(TaskChange::PlannedStart(Some(same_time_on(
                planned, new_start,
            ))));
        }
        changes
    }

    pub fn is_late(&self, task: &TodoTask, now: DateTime<Utc>) -> bool {
        if task.done || task.started_at.is_some() {
            return false;
        }
        if task.date.as_ref().map(|d| d.has_time) == Some(true) {
            return false;
        }
        let Some(planned) = self.scheduled_start(task, now) else {
            return false;
        };
        (now - planned).num_seconds() > 10 * 60
    }
}

pub fn active_project_ids(
    projects: &[Project],
    rules: &[ScheduleRule],
    now: DateTime<Utc>,
) -> Vec<String> {
    let known: HashSet<&str> = projects.iter().map(|p| p.data_source_id.as_str()).collect();
    let local_now = now.with_timezone(&Local);
    let minute = local_now.hour_minute();
    let weekday_num = weekday_to_apple_num(local_now.weekday());
    let yesterday_num = if weekday_num == 1 { 7 } else { weekday_num - 1 };

    let matched = rules.iter().find(|r| {
        let has_known = r.project_ids.iter().any(|id| known.contains(id.as_str()));
        if !has_known {
            return false;
        }
        rule_matches(r, weekday_num, yesterday_num, minute)
    });

    if let Some(rule) = matched {
        let wanted: HashSet<&str> = rule.project_ids.iter().map(String::as_str).collect();
        let active: Vec<String> = projects
            .iter()
            .filter(|p| wanted.contains(p.data_source_id.as_str()))
            .map(|p| p.data_source_id.clone())
            .collect();
        if !active.is_empty() {
            return active;
        }
    }
    projects.iter().map(|p| p.data_source_id.clone()).collect()
}

trait HourMinute {
    fn hour_minute(&self) -> i32;
}

impl HourMinute for DateTime<Local> {
    fn hour_minute(&self) -> i32 {
        use chrono::Timelike;
        (self.hour() as i32) * 60 + (self.minute() as i32)
    }
}

fn weekday_to_apple_num(w: Weekday) -> u8 {
    match w {
        Weekday::Sun => 1,
        Weekday::Mon => 2,
        Weekday::Tue => 3,
        Weekday::Wed => 4,
        Weekday::Thu => 5,
        Weekday::Fri => 6,
        Weekday::Sat => 7,
    }
}

fn rule_matches(rule: &ScheduleRule, today: u8, yesterday: u8, minute: i32) -> bool {
    let contains_day = |d: u8| rule.weekdays.is_empty() || rule.weekdays.contains(&d);
    if rule.start_minute == rule.end_minute {
        return contains_day(today);
    }
    if rule.start_minute < rule.end_minute {
        return contains_day(today) && minute >= rule.start_minute && minute < rule.end_minute;
    }
    (contains_day(today) && minute >= rule.start_minute)
        || (contains_day(yesterday) && minute < rule.end_minute)
}

fn long_term_status_rank(s: TaskStatus) -> u8 {
    match s {
        TaskStatus::Started => 0,
        TaskStatus::Blocked => 1,
        TaskStatus::Review => 2,
        TaskStatus::Ready => 3,
        TaskStatus::Open => 4,
        TaskStatus::Done => 5,
    }
}

fn is_same_occurrence(a: &TodoTask, b: &TodoTask) -> bool {
    if a.done || b.done || a.id == b.id || a.title != b.title || a.repeat.is_none() || a.repeat != b.repeat {
        return false;
    }
    let (Some(da), Some(db)) = (&a.date, &b.date) else {
        return false;
    };
    if da.has_time != db.has_time {
        return false;
    }
    if da.has_time {
        da.start == db.start
    } else {
        da.start.with_timezone(&Local).date_naive() == db.start.with_timezone(&Local).date_naive()
    }
}

pub fn local_midnight(day: NaiveDate) -> DateTime<Utc> {
    let naive = day.and_time(NaiveTime::MIN);
    Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap_or_else(|| Utc::now().with_timezone(&Local))
        .with_timezone(&Utc)
}

fn same_time_on(time: DateTime<Utc>, day: DateTime<Utc>) -> DateTime<Utc> {
    let t_local = time.with_timezone(&Local);
    let d_local = day.with_timezone(&Local).date_naive();
    let naive = d_local.and_time(t_local.time());
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(time)
}

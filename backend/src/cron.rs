//! Background jobs: scheduled deployments and backups, and cleanup of expired previews.

use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use cron::Schedule;

use crate::{backup, deploy, AppResult, AppState, Error};

/// Parse a standard five-field cron expression (UTC). The `cron` crate wants seconds first and
/// numbers weekdays from 1 = Sunday, while everyone else means 0 or 7 = Sunday, 1 = Monday.
pub fn parse(expression: &str) -> AppResult<Schedule> {
    let invalid = |why: String| Error::InvalidInput(format!("Invalid cron expression: {why}"));
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let normalized = match fields.as_slice() {
        [min, hour, day, month, weekday] => {
            let weekday = weekday_names(weekday)
                .ok_or_else(|| invalid(format!("bad weekday field \"{weekday}\"")))?;
            format!("0 {min} {hour} {day} {month} {weekday}")
        }
        // Six or seven fields: already in the crate's own format.
        [_, _, _, _, _, _] | [_, _, _, _, _, _, _] => fields.join(" "),
        _ => return Err(invalid("expected 5 fields".into())),
    };
    Schedule::from_str(&normalized).map_err(|e| invalid(e.to_string()))
}

/// Turn a numeric weekday field such as `1-5`, `*/2` or `0,6` into a list of names.
fn weekday_names(field: &str) -> Option<String> {
    const NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    if field == "*" || field == "?" || field.contains(|c: char| c.is_ascii_alphabetic()) {
        return Some(field.to_string());
    }
    let mut days = [false; 7];
    for part in field.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse::<usize>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let day = |s: &str| s.parse::<usize>().ok().filter(|d| *d <= 7);
        let (first, last) = match range.split_once('-') {
            _ if range == "*" => (0, 6),
            Some((a, b)) => (day(a)?, day(b)?),
            None if part.contains('/') => (day(range)?, 6),
            None => (day(range)?, day(range)?),
        };
        for d in (first..=last).step_by(step) {
            days[d % 7] = true;
        }
    }
    let names: Vec<&str> = (0..7).filter(|d| days[*d]).map(|d| NAMES[d]).collect();
    (!names.is_empty()).then(|| names.join(","))
}

/// Whether the schedule fires in `(since, until]`.
pub fn is_due(schedule: &Schedule, since: DateTime<Utc>, until: DateTime<Utc>) -> bool {
    schedule.after(&since).next().is_some_and(|t| t <= until)
}

/// Runs until the process exits. Each tick covers exactly the time since the previous one, so a
/// job fires once per scheduled time, never early.
pub async fn run(state: AppState) {
    let mut interval = tokio::time::interval(Duration::from_secs(15));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut since = Utc::now();
    loop {
        interval.tick().await;
        let now = Utc::now();
        if let Err(e) = run_due_jobs(&state, since, now).await {
            tracing::warn!("Cron: {e}");
        }
        if let Err(e) = deploy::preview::remove_expired(&state).await {
            tracing::warn!("Preview cleanup: {e}");
        }
        if let Err(e) = backup::run_due(&state, since, now).await {
            tracing::warn!("Backups: {e}");
        }
        if let Err(e) = backup::own_database(&state, now).await {
            tracing::warn!("Copying LightPup's database: {e}");
        }
        since = now;
    }
}

async fn run_due_jobs(state: &AppState, since: DateTime<Utc>, now: DateTime<Utc>) -> AppResult<()> {
    for job in state.db.get_enabled_scheduled_jobs().await? {
        let schedule = match parse(&job.cron_expression) {
            Ok(schedule) => schedule,
            Err(e) => {
                tracing::warn!("Cron job {}: {e}", job.id);
                continue;
            }
        };
        if !is_due(&schedule, since, now) {
            continue;
        }
        tracing::info!(
            "Cron job {} deploys application {}",
            job.id,
            job.application_id
        );
        let app = state.db.get_application(&job.application_id).await?;
        let version = if app.repo_url.is_some() {
            format!("scheduled-{}", now.format("%Y%m%d-%H%M%S"))
        } else {
            "latest".to_string()
        };
        deploy::start(state, app, version).await?;
        state
            .db
            .set_scheduled_job_last_run(&job.id, &now.to_rfc3339())
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn next(expression: &str, after: &str) -> DateTime<Utc> {
        parse(expression).unwrap().after(&at(after)).next().unwrap()
    }

    #[test]
    fn weekdays_follow_the_unix_convention() {
        // 2026-01-01 is a Thursday.
        let from = "2026-01-01T12:00:00Z";
        assert_eq!(next("0 0 * * 1", from), at("2026-01-05T00:00:00Z")); // Monday
        assert_eq!(next("0 0 * * 0", from), at("2026-01-04T00:00:00Z")); // Sunday
        assert_eq!(next("0 0 * * 7", from), at("2026-01-04T00:00:00Z"));
        assert_eq!(next("0 0 * * MON", from), at("2026-01-05T00:00:00Z"));
        assert_eq!(next("30 4 * * 1-5", from), at("2026-01-02T04:30:00Z"));
        assert_eq!(weekday_names("5-7").unwrap(), "Sun,Fri,Sat");
        assert_eq!(weekday_names("*/2").unwrap(), "Sun,Tue,Thu,Sat");
    }

    #[test]
    fn rejects_bad_expressions() {
        for bad in [
            "",
            "* * *",
            "61 * * * *",
            "* * * * 9",
            "* * * * 5-1",
            "a b c d e",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn fires_exactly_once_and_never_early() {
        let schedule = parse("0 * * * *").unwrap();
        let ticks: Vec<_> = (0..20)
            .map(|i| at("2026-01-01T11:58:07Z") + chrono::Duration::seconds(15 * i))
            .collect();
        let fired: Vec<_> = ticks
            .windows(2)
            .filter(|w| is_due(&schedule, w[0], w[1]))
            .collect();
        assert_eq!(fired.len(), 1);
        assert!(fired[0][1] >= at("2026-01-01T12:00:00Z"));
    }
}

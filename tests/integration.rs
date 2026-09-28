//! Public-API integration tests for metronome, driving the crate the way a
//! dependent would: `metronome::{CronExpr, ParseError, parse_jobs, Job,
//! JobsFileError}`. The schedule engine is generic over chrono time zones, so
//! the tests build concrete `DateTime<Utc>` instants and assert exact fire times.

use chrono::{DateTime, Datelike, TimeZone, Timelike, Utc};
use metronome::{parse_jobs, CronExpr, JobsFileError, ParseError};

fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

#[test]
fn parse_then_next_after_is_a_full_round_trip() {
    let e = CronExpr::parse("*/15 * * * *").unwrap();
    // Strictly after 00:07 the next quarter-hour boundary is 00:15.
    assert_eq!(e.next_after(&dt(2026, 1, 1, 0, 7)), Some(dt(2026, 1, 1, 0, 15)));
    // From exactly on a boundary it advances to the following one (strict >).
    assert_eq!(e.next_after(&dt(2026, 1, 1, 0, 15)), Some(dt(2026, 1, 1, 0, 30)));
}

#[test]
fn daily_midnight_rolls_over_to_the_next_day() {
    let e = CronExpr::parse("0 0 * * *").unwrap();
    assert_eq!(e.next_after(&dt(2026, 1, 1, 13, 45)), Some(dt(2026, 1, 2, 0, 0)));
    // Even standing exactly at midnight, the next fire is tomorrow.
    assert_eq!(e.next_after(&dt(2026, 1, 1, 0, 0)), Some(dt(2026, 1, 2, 0, 0)));
}

#[test]
fn weekly_day_of_week_lands_on_the_right_weekday() {
    // 2026-01-01 is a Thursday; the next Monday 09:00 is 2026-01-05.
    let e = CronExpr::parse("0 9 * * 1").unwrap();
    let next = e.next_after(&dt(2026, 1, 1, 10, 0)).unwrap();
    assert_eq!(next, dt(2026, 1, 5, 9, 0));
    assert_eq!(next.weekday().num_days_from_sunday(), 1); // Monday
}

#[test]
fn next_n_returns_count_strictly_increasing_instants() {
    let e = CronExpr::parse("0 * * * *").unwrap(); // top of every hour
    let times = e.next_n(&dt(2026, 3, 10, 8, 30), 4);
    assert_eq!(times.len(), 4);
    assert_eq!(
        times,
        vec![
            dt(2026, 3, 10, 9, 0),
            dt(2026, 3, 10, 10, 0),
            dt(2026, 3, 10, 11, 0),
            dt(2026, 3, 10, 12, 0),
        ]
    );
    // Monotonic and minute-truncated.
    for w in times.windows(2) {
        assert!(w[0] < w[1]);
        assert_eq!(w[0].second(), 0);
    }
}

#[test]
fn leap_day_only_fires_in_a_leap_year() {
    // Feb 29 does not exist in 2027; the next occurrence after 2026 is 2028.
    let e = CronExpr::parse("0 0 29 2 *").unwrap();
    assert_eq!(e.next_after(&dt(2026, 3, 1, 0, 0)), Some(dt(2028, 2, 29, 0, 0)));
}

#[test]
fn dom_and_dow_are_a_union_when_both_restricted() {
    // "13th of the month OR any Friday". 2026-01-02 is the first Friday of the
    // year, which precedes the 13th, so the union fires on the Friday.
    let e = CronExpr::parse("0 0 13 * 5").unwrap();
    let next = e.next_after(&dt(2026, 1, 1, 0, 0)).unwrap();
    assert_eq!(next, dt(2026, 1, 2, 0, 0));
    assert_eq!(next.weekday().num_days_from_sunday(), 5); // Friday
}

#[test]
fn day_of_week_seven_is_sunday_like_zero() {
    let from = dt(2026, 1, 1, 12, 0);
    let with_seven = CronExpr::parse("0 0 * * 7").unwrap().next_after(&from);
    let with_zero = CronExpr::parse("0 0 * * 0").unwrap().next_after(&from);
    assert_eq!(with_seven, with_zero);
    assert_eq!(with_seven.unwrap().weekday().num_days_from_sunday(), 0);
}

#[test]
fn ranges_lists_and_steps_all_parse() {
    assert!(CronExpr::parse("1-5 * * * *").is_ok());
    assert!(CronExpr::parse("0,15,30,45 * * * *").is_ok());
    assert!(CronExpr::parse("*/20 0-6 1,15 */3 mon".replace("mon", "1").as_str()).is_ok());
    // A restricted list fires only on its listed minutes.
    let e = CronExpr::parse("0,30 * * * *").unwrap();
    assert_eq!(e.next_after(&dt(2026, 1, 1, 0, 5)), Some(dt(2026, 1, 1, 0, 30)));
    assert_eq!(e.next_after(&dt(2026, 1, 1, 0, 45)), Some(dt(2026, 1, 1, 1, 0)));
}

#[test]
fn malformed_expressions_return_typed_errors() {
    // Many error enums do not derive PartialEq for their String payloads, so
    // match on the variant.
    assert!(matches!(CronExpr::parse("* * * *"), Err(ParseError::WrongFieldCount(4))));
    assert!(matches!(CronExpr::parse("* * * * * *"), Err(ParseError::WrongFieldCount(6))));
    assert!(matches!(CronExpr::parse("60 * * * *"), Err(ParseError::OutOfBounds(_))));
    assert!(matches!(CronExpr::parse("* 24 * * *"), Err(ParseError::OutOfBounds(_))));
    assert!(matches!(CronExpr::parse("5-1 * * * *"), Err(ParseError::BadRange(_))));
    assert!(matches!(CronExpr::parse("*/0 * * * *"), Err(ParseError::BadStep(_))));
    assert!(matches!(CronExpr::parse("x * * * *"), Err(ParseError::BadValue(_))));
}

#[test]
fn parse_jobs_reads_a_full_file_skipping_comments_and_blanks() {
    let content = "\
# a comment
*/15 * * * *  echo hi

0 9 * * 1 run backup --now
";
    let jobs = parse_jobs(content).unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].command, "echo hi");
    assert_eq!(jobs[0].line, 2);
    assert_eq!(jobs[1].command, "run backup --now");
    assert_eq!(jobs[1].line, 4);
    // The parsed expr is a working CronExpr.
    assert_eq!(jobs[1].expr.next_after(&dt(2026, 1, 1, 0, 0)), Some(dt(2026, 1, 5, 9, 0)));
}

#[test]
fn parse_jobs_reports_the_offending_line() {
    // Missing command after a valid expression.
    assert!(matches!(
        parse_jobs("* * * * *\n"),
        Err(JobsFileError::MissingCommand { line: 1 })
    ));
    // A bad cron field is reported with its line number and inner ParseError.
    let err = parse_jobs("# ok\n99 * * * * echo boom\n").unwrap_err();
    assert!(matches!(err, JobsFileError::Parse { line: 2, source: ParseError::OutOfBounds(_) }));
    // Too few fields on the line.
    assert!(matches!(
        parse_jobs("* * *\n").unwrap_err(),
        JobsFileError::Parse { line: 1, source: ParseError::WrongFieldCount(_) }
    ));
}

#[test]
fn scheduling_is_deterministic() {
    let e = CronExpr::parse("*/7 3-5 * * *").unwrap();
    let from = dt(2026, 6, 15, 2, 59);
    assert_eq!(e.next_after(&from), e.next_after(&from));
    assert_eq!(e.next_n(&from, 5), e.next_n(&from, 5));
}

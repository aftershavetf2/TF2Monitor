use jiff::{
    Timestamp, Unit,
    civil::Date,
    tz::{Offset, TimeZone},
};
use std::error::Error;

// From https://stevedonovan.github.io/rust-gentle-intro/6-error-handling.html
// Thanks Steve.
pub type BoxResult<T> = Result<T, Box<dyn Error>>;

pub fn utc_today() -> Date {
    Offset::UTC.to_datetime(Timestamp::now()).date()
}

pub fn duration_as_string(when: Timestamp, now: Timestamp, zone: &TimeZone) -> String {
    let elapsed = now.duration_since(when).abs();
    if elapsed.as_hours() < 24 {
        return "Today".to_string();
    }

    let date = zone.to_datetime(when).date();
    let today = zone.to_datetime(now).date();
    if let Ok(span) = date.min(today).until((Unit::Year, date.max(today))) {
        if span.get_years() != 0 {
            return format!("{}y ", span.get_years());
        }
        if span.get_months() != 0 {
            return format!("{}mo ", span.get_months());
        }
        if span.get_days() != 0 {
            return format!("{}days ", span.get_days());
        }
    }

    format!("{}h ", elapsed.as_hours())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::SignedDuration;

    #[test]
    fn account_age_uses_elapsed_hours_for_today_and_local_dates_for_months() {
        let zone = TimeZone::fixed(Offset::from_hours(2).unwrap());
        let now = "2026-05-01T00:00:00Z".parse::<Timestamp>().unwrap();

        assert_eq!(
            duration_as_string(now - SignedDuration::from_hours(23), now, &zone),
            "Today"
        );
        assert_eq!(
            duration_as_string(now - SignedDuration::from_hours(24), now, &zone),
            "1days "
        );

        let created = "2026-03-31T23:00:00Z".parse::<Timestamp>().unwrap();
        assert_eq!(duration_as_string(created, now, &zone), "1mo ");
    }
}

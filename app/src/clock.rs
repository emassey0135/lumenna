//! How a reader writes a time and a date, handed to the app as its locale: the parts the core
//! leaves to a platform. Saying "Today" and joining a line are the core's.

use lumenna_records::proposals::TimeStyle;

/// The reader's clock, English for now.
pub struct Clock {
    pub style: TimeStyle,
}

const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

impl lumenna_ffi::Locale for Clock {
    fn time(&self, hour: i8, minute: i8) -> String {
        match self.style {
            TimeStyle::TwentyFourHour => format!("{hour:02}:{minute:02}"),
            TimeStyle::TwelveHour => {
                let (twelve, half) = match hour {
                    0 => (12, "AM"),
                    1..=11 => (hour, "AM"),
                    12 => (12, "PM"),
                    _ => (hour - 12, "PM"),
                };
                format!("{twelve}:{minute:02} {half}")
            }
        }
    }

    fn date(&self, year: i16, month: i8, day: i8, with_year: bool) -> String {
        let Ok(date) = jiff::civil::Date::new(year, month, day) else { return format!("{year}-{month:02}-{day:02}") };
        let weekday = WEEKDAYS[usize::try_from(date.weekday().to_monday_zero_offset()).unwrap_or(0)];
        let month = MONTHS[usize::try_from(month - 1).unwrap_or(0)];
        if with_year { format!("{weekday}, {month} {day}, {year}") } else { format!("{weekday}, {month} {day}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_ffi::Locale;

    #[test]
    fn a_time_is_written_as_the_clock_is_set() {
        let twelve = Clock { style: TimeStyle::TwelveHour };
        assert_eq!(twelve.time(0, 5), "12:05 AM");
        assert_eq!(twelve.time(14, 30), "2:30 PM");
        assert_eq!(Clock { style: TimeStyle::TwentyFourHour }.time(9, 5), "09:05");
    }

    #[test]
    fn a_date_names_its_weekday_and_month() {
        let clock = Clock { style: TimeStyle::TwelveHour };
        assert_eq!(clock.date(2026, 11, 23, false), "Monday, November 23");
        assert_eq!(clock.date(2026, 11, 23, true), "Monday, November 23, 2026");
    }
}

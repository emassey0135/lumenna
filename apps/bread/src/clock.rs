//! How a reader writes a time and a date, handed to the app as its locale: the core's own English
//! (`speech::English`), since the readers have no locale an app can ask for, in the clock this
//! device's `clock` setting says, since they have no clock setting either.

use std::sync::atomic::{AtomicBool, Ordering};

use lumenna_app::speech::{English, Formats};
use lumenna_ffi::Device;
use lumenna_records::proposals::TimeStyle;

/// The reader's clock, as the setting last said it.
#[derive(Default)]
pub struct Clock {
    twenty_four: AtomicBool,
}

impl Clock {
    pub fn set(&self, style: TimeStyle) {
        self.twenty_four.store(style == TimeStyle::TwentyFourHour, Ordering::Relaxed);
    }

    fn english(&self) -> English {
        English { twelve_hour: !self.twenty_four.load(Ordering::Relaxed) }
    }
}

impl lumenna_ffi::Locale for Clock {
    fn time(&self, hour: i8, minute: i8) -> String {
        self.english().time(hour, minute)
    }

    fn date(&self, year: i16, month: i8, day: i8, with_year: bool) -> String {
        self.english().date(year, month, day, with_year)
    }
}

/// The clock the setting says; one never set is set to 12 hours, which is what the readers here
/// have, so the settings show the clock in use.
pub fn setting(device: &Device) -> TimeStyle {
    device.clock_setting().unwrap_or_else(|| {
        let _ = device.set_setting("clock".to_owned(), "12-hour".to_owned());
        TimeStyle::TwelveHour
    })
}

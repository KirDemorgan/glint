//! Calendar days as the user's clock shows them.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{HSTRING, PCWSTR};

/// 1 January 1970 in the 100-nanosecond steps since 1601 that Windows counts.
const UNIX_START: u64 = 116_444_736_000_000_000;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Words and formats for naming days in one language.
#[derive(Debug, Clone, Copy)]
pub struct DayText {
    pub locale: &'static str,
    pub today: &'static str,
    pub yesterday: &'static str,
    /// A date in the current year.
    pub format: &'static str,
    pub format_with_year: &'static str,
}

/// The name of the day `time` falls on, seen from `now`.
pub(crate) fn name(time: SystemTime, now: SystemTime, text: &DayText) -> String {
    let (Some(day), Some(today)) = (local(time), local(now)) else {
        return String::new();
    };
    if is_same_day(&day, &today) {
        return text.today.to_owned();
    }
    let yesterday = now.checked_sub(DAY).and_then(local);
    if yesterday.is_some_and(|yesterday| is_same_day(&day, &yesterday)) {
        return text.yesterday.to_owned();
    }
    let format = if day.wYear == today.wYear {
        text.format
    } else {
        text.format_with_year
    };
    written(&day, text.locale, format)
}

fn is_same_day(a: &SYSTEMTIME, b: &SYSTEMTIME) -> bool {
    (a.wYear, a.wMonth, a.wDay) == (b.wYear, b.wMonth, b.wDay)
}

fn local(time: SystemTime) -> Option<SYSTEMTIME> {
    let since_1970 = time.duration_since(UNIX_EPOCH).ok()?.as_nanos() / 100;
    let ticks = u64::try_from(since_1970).ok()?.checked_add(UNIX_START)?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: converts between plain values on this stack.
    unsafe {
        FileTimeToSystemTime(&raw const file_time, &raw mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &raw const utc, &raw mut local).ok()?;
    }
    Some(local)
}

fn written(day: &SYSTEMTIME, locale: &str, format: &str) -> String {
    let mut buffer = [0; 80];
    // SAFETY: every pointer outlives the call, which writes at most the buffer's length.
    let length = unsafe {
        GetDateFormatEx(
            &HSTRING::from(locale),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(std::ptr::from_ref(day)),
            &HSTRING::from(format),
            Some(&mut buffer),
            PCWSTR::null(),
        )
    };
    let letters = usize::try_from(length).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&buffer[..letters])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HomeText;

    fn noon(days_after_1970: u64) -> SystemTime {
        UNIX_EPOCH + DAY * days_after_1970 as u32 + DAY / 2
    }

    #[test]
    fn days_are_named_as_people_say_them() {
        const LAST_OF_2024: u64 = 20_088;
        let now = noon(LAST_OF_2024);
        let russian = |days_ago| name(noon(LAST_OF_2024 - days_ago), now, &HomeText::RUSSIAN.day);
        assert_eq!(russian(0), "Сегодня");
        assert_eq!(russian(1), "Вчера");
        assert_eq!(russian(2), "29 декабря");
        assert_eq!(russian(366), "31 декабря 2023");
        let english = |days_ago| name(noon(LAST_OF_2024 - days_ago), now, &HomeText::ENGLISH.day);
        assert_eq!(english(2), "December 29");
        assert_eq!(english(366), "December 31, 2023");
    }
}

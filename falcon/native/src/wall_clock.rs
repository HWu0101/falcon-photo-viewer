//! Camera dates are wall-clock seconds. File-time Timeline sorts keep UTC instants for order,
//! and use the local offset at each instant for calendar headings. Date taken also uses this
//! conversion for its file-time fallback. A worker keeps one cache per tree session.
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn epoch(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs().min(i64::MAX as u64) as i64,
        Err(e) => -(e.duration().as_secs() as i64) - i64::from(e.duration().subsec_nanos() != 0),
    }
}

/// Calendar arithmetic for Unix's localtime fields; no time-zone inference here.
#[cfg(unix)]
fn civil_secs(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    fn leap(y: i64) -> bool {
        y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
    }
    fn before(y: i64) -> i64 {
        let n = y - 1;
        365 * n + n.div_euclid(4) - n.div_euclid(100) + n.div_euclid(400)
    }
    let months = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut days = before(year) - before(1970) + day - 1;
    for m in 1..month {
        days += months[(m - 1) as usize] + i64::from(m == 2 && leap(year));
    }
    days * 86400 + hour * 3600 + minute * 60 + second
}

/// Platform answer for a single UTC second. Failure retains UTC rather than inventing a date.
#[cfg(windows)]
fn platform_secs(secs: i64) -> i64 {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    // Kernel32 system-time APIs, available on every supported Windows release. Only a null time-zone
    // pointer is used, meaning the current system zone with its rules for the requested year.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToSystemTime(file: *const FILETIME, system: *mut SYSTEMTIME) -> i32;
        fn SystemTimeToFileTime(system: *const SYSTEMTIME, file: *mut FILETIME) -> i32;
        fn SystemTimeToTzSpecificLocalTimeEx(
            zone: *const std::ffi::c_void,
            utc: *const SYSTEMTIME,
            local: *mut SYSTEMTIME,
        ) -> i32;
    }
    const OFFSET: i64 = 11_644_473_600;
    let Some(ticks) = secs
        .checked_add(OFFSET)
        .filter(|s| *s >= 0)
        .and_then(|s| (s as u64).checked_mul(10_000_000))
    else {
        return secs;
    };
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    let mut result = FILETIME::default();
    // SAFETY: all pointers name live correctly laid-out Windows structs; output is read only on success.
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &utc, &mut local) == 0
            || SystemTimeToFileTime(&local, &mut result) == 0
        {
            return secs;
        }
    }
    (((u64::from(result.dwHighDateTime) << 32) | u64::from(result.dwLowDateTime)) / 10_000_000)
        as i64
        - OFFSET
}

#[cfg(unix)]
fn platform_secs(secs: i64) -> i64 {
    // Supported Unix targets (macOS arm64/x86_64) use a signed 64-bit time_t.
    let t: libc::time_t = secs;
    let mut out = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r writes the supplied tm on success; it holds no global static result.
    unsafe {
        if libc::localtime_r(&t, out.as_mut_ptr()).is_null() {
            return secs;
        }
        let tm = out.assume_init();
        civil_secs(
            i64::from(tm.tm_year) + 1900,
            i64::from(tm.tm_mon) + 1,
            i64::from(tm.tm_mday),
            i64::from(tm.tm_hour),
            i64::from(tm.tm_min),
            i64::from(tm.tm_sec),
        )
    }
}
#[cfg(not(any(windows, unix)))]
fn platform_secs(secs: i64) -> i64 {
    secs
}

pub(crate) fn wall_clock_secs(t: SystemTime) -> i64 {
    platform_secs(epoch(t))
}

/// A camera-clock calendar date. `day_key` is the signed day from 1970; weekday is Monday = 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CalendarDate {
    pub(crate) year: i64,
    pub(crate) month: u8,
    pub(crate) day: u8,
    pub(crate) weekday: u8,
    pub(crate) day_key: i64,
}

/// Inverse of the Gregorian arithmetic used by `exif_datetime_epoch`; no platform or file read.
pub(crate) fn calendar_date(seconds: i64) -> CalendarDate {
    let day_key = seconds.div_euclid(86_400);
    let z = day_key + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    CalendarDate { year: yoe + era * 400 + i64::from(month <= 2), month: month as u8,
        day: day as u8, weekday: (day_key + 3).rem_euclid(7) as u8, day_key }
}

/// A worker's per-tree cache. Only UTC days whose two endpoint offsets agree use one offset;
/// transition days ask the platform at each instant. Starting another tree creates a fresh cache.
#[derive(Default)]
pub(crate) struct WallClock {
    days: HashMap<i64, Option<i64>>,
    pub(crate) calls: usize,
}
impl WallClock {
    pub(crate) fn secs(&mut self, t: SystemTime) -> i64 {
        self.local_seconds(epoch(t))
    }
    /// Convert an already-extracted UTC second for its displayed calendar date.
    pub(crate) fn local_seconds(&mut self, utc: i64) -> i64 {
        self.with(utc, platform_secs)
    }
    #[cfg(test)]
    pub(crate) fn seed_day_offset(&mut self, utc: i64, offset: i64) {
        self.days.insert(utc.div_euclid(86_400), Some(offset));
    }
    fn with(&mut self, secs: i64, mut platform: impl FnMut(i64) -> i64) -> i64 {
        let day = secs.div_euclid(86400);
        let offset = *self.days.entry(day).or_insert_with(|| {
            self.calls += 2;
            let a = day * 86400;
            let b = a + 86399;
            let lo = platform(a) - a;
            let hi = platform(b) - b;
            (lo == hi).then_some(lo)
        });
        match offset {
            Some(n) => secs + n,
            None => {
                self.calls += 1;
                platform(secs)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    /// Falsifier: truncate the day toward zero instead of flooring it at midnight.
    #[test]
    fn b4_calendar_cuts_follow_wall_clock_midnights_and_leap_days() {
        for (text, want) in [
            ("1969:12:31 23:59:59", (1969, 12, 31, 2)),
            ("1970:01:01 00:00:00", (1970, 1, 1, 3)),
            ("1999:12:31 23:59:59", (1999, 12, 31, 4)),
            ("2000:02:29 23:59:59", (2000, 2, 29, 1)),
            ("2000:03:01 00:00:00", (2000, 3, 1, 2)),
            ("2024:02:29 08:00:00", (2024, 2, 29, 3)),
            ("2100:03:01 00:00:00", (2100, 3, 1, 0)),
        ] {
            let c = calendar_date(crate::support::exif_datetime_epoch(text).unwrap());
            assert_eq!((c.year, c.month, c.day, c.weekday), want);
        }
        // The converted 08:00 local key, not its previous-day UTC instant, reaches the calendar.
        let local = WallClock::default().with(22 * 3600, |s| s + 10 * 3600);
        assert_eq!(calendar_date(local).day_key, 1);
    }
    /// Falsifier: use UTC directly, or reuse the offset of the first date for every day.
    #[test]
    fn b3_wall_clock_agrees_with_platform_and_reuses_day_offsets() {
        let start = 631152000i64; // 1990-01-01 UTC
        let end = 2208988800i64; // 2040-01-01 UTC
        let mut cache = WallClock::default();
        for i in 0..10000 {
            let s = start + (end - start) * i / 9999;
            assert_eq!(
                cache.secs(UNIX_EPOCH + Duration::from_secs(s as u64)),
                platform_secs(s)
            );
        }
        // Find every transition in the platform's own zone, then check both sides to the second.
        let mut transitions = 0;
        let mut a = start;
        while a < end {
            let b = a + 86400;
            if platform_secs(a) - a != platform_secs(b) - b {
                let (mut lo, mut hi) = (a, b);
                let offset = platform_secs(a) - a;
                while hi - lo > 1 {
                    let m = (lo + hi) / 2;
                    if platform_secs(m) - m == offset {
                        lo = m
                    } else {
                        hi = m
                    }
                }
                for s in [lo - 1, lo, hi, hi + 1] {
                    assert_eq!(
                        cache.secs(UNIX_EPOCH + Duration::from_secs(s as u64)),
                        platform_secs(s)
                    );
                }
                transitions += 1;
            }
            a = b;
        }
        let mut cache = WallClock::default();
        for i in 0..300000 {
            let s = start + i * 30;
            assert_eq!(
                cache.secs(UNIX_EPOCH + Duration::from_secs(s as u64)),
                platform_secs(s)
            );
        }
        assert!(cache.calls < 300000);
        eprintln!("wall clock: 10000 instants, {transitions} transitions, {} platform calls / 300000 photos",cache.calls);
        // Stable test zone independent of the machine: 08:00 local stays on that local calendar day.
        assert_eq!(
            WallClock::default().with(22 * 3600, |s| s + 10 * 3600),
            32 * 3600
        );
        let mut cache = WallClock::default();
        for s in [0, 40000, 43200, 50000, 86399] {
            assert_eq!(
                cache.with(s, |n| n + if n < 43200 { 36000 } else { 39600 }),
                s + if s < 43200 { 36000 } else { 39600 }
            );
        }
    }
}

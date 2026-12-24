//! The version of the app, as people read it.
//!
//! A release is named after its day: `2026.12.24`, and the day's second one
//! `2026.12.24.1`. Cargo and Tauri accept only three numbers without leading
//! zeros, so the build and the updater's manifest carry it as `2026.1224.0`
//! and `2026.1224.1`; `scripts/release-version.mjs` writes that form. Only
//! the updater compares it. Whatever shows a version, or compares it with the
//! changelog's, takes it from here.

/// The version of this build. `0.0.0` in one that is no release.
pub fn current() -> String {
    shown(env!("CARGO_PKG_VERSION"))
}

/// A carried version in the form of its release. One that is not a calendar
/// version stays as it is.
pub fn shown(carried: &str) -> String {
    calendar(carried).unwrap_or_else(|| carried.to_string())
}

fn calendar(carried: &str) -> Option<String> {
    let numbers: Vec<u32> = carried.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
    let [year @ 2000..=9999, date, count] = numbers[..] else {
        return None;
    };
    let (month, day) = (date / 100, date % 100);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let release = format!("{year}.{month:02}.{day:02}");
    Some(if count == 0 { release } else { format!("{release}.{count}") })
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn a_carried_version_reads_as_its_release() {
        assert_eq!(shown("2026.1224.0"), "2026.12.24");
        assert_eq!(shown("2026.1224.1"), "2026.12.24.1");
        assert_eq!(shown("2027.105.0"), "2027.01.05");
    }

    #[test]
    fn any_other_version_stays_as_it_is() {
        for version in ["0.0.0", "0.41.9", "2026.1224.0-rc", "2026.1324.0", "2026.1200.0"] {
            assert_eq!(shown(version), version);
        }
    }
}

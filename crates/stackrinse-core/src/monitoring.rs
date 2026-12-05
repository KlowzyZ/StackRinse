//! Pure clock and threshold policy for read-only monitoring.
use serde::{Deserialize, Serialize};

pub const MINUTE_MS: i64 = 60_000;
pub const START_WINDOW_MS: i64 = 2 * MINUTE_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cadence {
    Daily,
    Weekly,
}

impl Cadence {
    pub const fn interval(self) -> i64 {
        match self {
            Self::Daily => 24 * 60 * MINUTE_MS,
            Self::Weekly => 7 * 24 * 60 * MINUTE_MS,
        }
    }

    /// The first anchored occurrence after the observation time. Advancing one
    /// old occurrence never produces a queue of catch-up scans.
    pub fn next_after(self, due: i64, now: i64) -> i64 {
        let interval = self.interval();
        let slots = now.saturating_sub(due).max(0) / interval + 1;
        due.saturating_add(slots.saturating_mul(interval))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Pending,
    Due,
    Missed,
}

pub fn arrival(due: i64, now: i64, opened: i64) -> Arrival {
    if now < due {
        Arrival::Pending
    } else if due < opened || now.saturating_sub(due) >= START_WINDOW_MS {
        Arrival::Missed
    } else {
        Arrival::Due
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FreeSpace {
    pub minimum_bytes: Option<u64>,
    pub minimum_percent: Option<u8>,
}

impl FreeSpace {
    pub fn valid(self) -> bool {
        self.minimum_bytes.is_none_or(|bytes| bytes > 0)
            && self
                .minimum_percent
                .is_none_or(|percent| (1..=99).contains(&percent))
            && (self.minimum_bytes.is_some() || self.minimum_percent.is_some())
    }

    pub fn low(self, available: u64, total: u64) -> Option<bool> {
        if !self.valid() || total == 0 || available > total {
            return None;
        }
        Some(
            self.minimum_bytes.is_some_and(|limit| available < limit)
                || self.minimum_percent.is_some_and(|limit| {
                    u128::from(available) * 100 < u128::from(total) * u128::from(limit)
                }),
        )
    }
}

pub fn growth(before: u64, after: u64, minimum: u64) -> Option<u64> {
    let delta = after.checked_sub(before)?;
    (minimum > 0 && delta >= minimum).then_some(delta)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdStatus {
    WithinLimit,
    Exceeded,
    Incomplete,
    Cancelled,
}

pub fn threshold(complete: bool, cancelled: bool, observed: u64, limit: u64) -> ThresholdStatus {
    if cancelled {
        ThresholdStatus::Cancelled
    } else if !complete {
        ThresholdStatus::Incomplete
    } else if observed > limit {
        ThresholdStatus::Exceeded
    } else {
        ThresholdStatus::WithinLimit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_windows_run_and_large_jumps_skip_in_constant_time() {
        let due = 1_800_000_000_000;
        assert_eq!(arrival(due, due - 1, due - 500), Arrival::Pending);
        assert_eq!(arrival(due, due + START_WINDOW_MS - 1, due), Arrival::Due);
        assert_eq!(arrival(due, due + START_WINDOW_MS, due), Arrival::Missed);
        assert_eq!(arrival(due, due + 1, due + 1), Arrival::Missed);
        for cadence in [Cadence::Daily, Cadence::Weekly] {
            let interval = cadence.interval();
            let after = due + interval * 900 + 60;
            let next = cadence.next_after(due, after);
            assert_eq!(next, due + 901 * interval);
            assert_eq!(arrival(next, due, due - 10), Arrival::Pending);
        }
    }

    #[test]
    fn clocks_use_utc_elapsed_intervals_across_both_dst_transitions() {
        // These anchors precede the spring-forward and fall-back days in New York.
        for anchor in [1_772_877_600_000, 1_793_440_800_000] {
            let next = Cadence::Daily.next_after(anchor, anchor);
            assert_eq!(next - anchor, 86_400_000);
            assert_eq!(arrival(next, anchor, anchor), Arrival::Pending);
            assert_eq!(arrival(next, next, anchor), Arrival::Due);
        }
    }

    #[test]
    fn thresholds_handle_partial_data_and_wide_values() {
        assert_eq!(threshold(true, false, 20, 20), ThresholdStatus::WithinLimit);
        assert_eq!(threshold(true, false, 21, 20), ThresholdStatus::Exceeded);
        assert_eq!(threshold(false, false, 21, 20), ThresholdStatus::Incomplete);
        assert_eq!(threshold(false, true, 21, 20), ThresholdStatus::Cancelled);
        let spec = FreeSpace {
            minimum_bytes: None,
            minimum_percent: Some(10),
        };
        assert_eq!(spec.low(u64::MAX / 5, u64::MAX), Some(false));
        assert_eq!(spec.low(u64::MAX / 20, u64::MAX), Some(true));
        assert_eq!(spec.low(2, 1), None);
        assert_eq!(growth(2, u64::MAX, 3), Some(u64::MAX - 2));
        assert_eq!(growth(3, 2, 1), None);
    }
}

#[cfg(test)]
#[test]
fn saved_folder_binding_refuses_replacements_and_missing_paths() {
    use crate::storage::profile_root;
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    let original = profile_root(&root).unwrap();
    std::fs::write(root.join("source"), b"normal project change").unwrap();
    assert_eq!(profile_root(&root).unwrap(), original);
    std::fs::rename(&root, root.with_file_name("old")).unwrap();
    assert!(profile_root(&root).is_err());
    std::fs::create_dir(&root).unwrap();
    assert_ne!(profile_root(&root).unwrap(), original);
}

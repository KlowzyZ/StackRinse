//! Recovery decisions shared by the read-only workbench and disposable fixtures.
//! The protocol has no filesystem-write interface.
use serde::Serialize;
use std::{
    fmt,
    str::FromStr,
    time::{Duration, Instant},
};

pub const JOURNAL_APPLICATION_ID: i64 = 0x53525243;
pub const JOURNAL_VERSION: i64 = 1;

/// Journal shared by the disposable writer and the read-only application projection.
pub const JOURNAL_SCHEMA: &str = "
BEGIN IMMEDIATE;
CREATE TABLE item(
    op TEXT PRIMARY KEY, plan TEXT UNIQUE NOT NULL, scan TEXT NOT NULL,
    plan_version INTEGER NOT NULL CHECK(plan_version=1), generation INTEGER NOT NULL,
    rule INTEGER NOT NULL, created_ms TEXT NOT NULL, ttl_ms INTEGER NOT NULL,
    original TEXT NOT NULL, destination TEXT NOT NULL, source_parent TEXT NOT NULL,
    vault_parent TEXT NOT NULL, identity TEXT NOT NULL, bytes INTEGER NOT NULL,
    evidence TEXT NOT NULL, checks TEXT NOT NULL
);
CREATE TABLE event(
    seq INTEGER PRIMARY KEY, op TEXT NOT NULL REFERENCES item(op),
    state TEXT NOT NULL, detail TEXT NOT NULL
);
CREATE INDEX event_operation ON event(op, seq);
PRAGMA application_id=0x53525243;
PRAGMA user_version=1;
COMMIT;
";

macro_rules! states {
    ($($state:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum State { $($state),+ }

        impl fmt::Display for State {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self { $(Self::$state => $name),+ })
            }
        }

        impl FromStr for State {
            type Err = UnknownState;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value { $($name => Ok(Self::$state),)+ _ => Err(UnknownState) }
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Unknown recovery state")]
pub struct UnknownState;

states! {
    Authorized => "authorized",
    Refused => "refused",
    MoveIntent => "move_intent",
    Failed => "failed",
    Quarantined => "quarantined",
    Interrupted => "interrupted",
    RestoreIntent => "restore_intent",
    RestoreRefused => "restore_refused",
    RestoreFailed => "restore_failed",
    RestoreInterrupted => "restore_interrupted",
    Restored => "restored",
    Ambiguous => "ambiguous",
}

impl State {
    pub fn can_follow(self, previous: Option<Self>) -> bool {
        use State::*;
        matches!(
            (previous, self),
            (None, Authorized)
                | (
                    Some(Authorized),
                    Refused | Interrupted | MoveIntent | Ambiguous
                )
                | (
                    Some(MoveIntent),
                    Failed | Quarantined | Ambiguous | Interrupted
                )
                | (
                    Some(Quarantined | RestoreRefused | RestoreFailed | RestoreInterrupted),
                    RestoreIntent | RestoreRefused
                )
                | (
                    Some(RestoreIntent),
                    Restored | RestoreFailed | Ambiguous | RestoreInterrupted
                )
        )
    }

    pub fn pending(self) -> bool {
        matches!(
            self,
            Self::Authorized | Self::MoveIntent | Self::RestoreIntent
        )
    }

    pub fn recorded_in_vault(self) -> bool {
        matches!(
            self,
            Self::Quarantined
                | Self::RestoreRefused
                | Self::RestoreFailed
                | Self::RestoreInterrupted
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    Missing,
    Matching,
    Uncertain,
}

/// Interpret observations from both slots. A conclusion can be journaled after
/// the platform's durability checks. This function never requests a retry.
pub fn reconcile(state: State, original: Slot, vault: Slot) -> Option<State> {
    use Slot::{Matching, Missing};
    use State::*;
    match (state, original, vault) {
        (Authorized | MoveIntent, Matching, Missing) => Some(Interrupted),
        (MoveIntent, Missing, Matching) => Some(Quarantined),
        (RestoreIntent, Matching, Missing) => Some(Restored),
        (RestoreIntent, Missing, Matching) => Some(RestoreInterrupted),
        (pending, _, _) if pending.pending() => Some(Ambiguous),
        _ => None,
    }
}

/// Combine the native return value with observations made after the call.
/// Only matching slot evidence and native success can complete an operation.
pub fn operation_outcome(
    intent: State,
    succeeded: bool,
    original: Slot,
    vault: Slot,
) -> Option<State> {
    if !matches!(intent, State::MoveIntent | State::RestoreIntent) {
        return None;
    }
    match (succeeded, reconcile(intent, original, vault)?) {
        (false, State::Interrupted) => Some(State::Failed),
        (false, State::RestoreInterrupted) => Some(State::RestoreFailed),
        (false, _) | (true, State::Interrupted | State::RestoreInterrupted) => {
            Some(State::Ambiguous)
        }
        (true, other) => Some(other),
    }
}

/// An in-process monotonic snapshot. A new scan or any policy edit changes its
/// epoch, including an edit that eventually restores the original preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Epoch {
    pub scan: u64,
    pub policy: u64,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthorizationError {
    #[error("stale plan or changed scan policy")]
    Stale,
    #[error("review authorization expired")]
    Expired,
    #[error("inventory cancelled")]
    Cancelled,
}

pub struct Review<T> {
    data: T,
    epoch: Epoch,
    issued: Instant,
}

impl<T> Review<T> {
    pub fn new(data: T, epoch: Epoch, now: Instant) -> Self {
        Self {
            data,
            epoch,
            issued: now,
        }
    }

    /// Only the caller that controls the review can consume it. Nothing in the
    /// serialized history or journal can create this in-memory value.
    pub fn approve(self) -> Approved<T> {
        Approved(self)
    }
}

pub struct Approved<T>(Review<T>);

/// A single consumed approval and its monotonic authorization boundary. An
/// executor must hold its policy lock while checking this value and dispatching.
pub struct Execution<T> {
    data: T,
    epoch: Epoch,
    issued: Instant,
    ttl: Duration,
}

impl<T> Execution<T> {
    pub fn data(&self) -> &T {
        &self.data
    }

    pub fn check(
        &self,
        current: Epoch,
        cancelled: bool,
        now: Instant,
    ) -> Result<(), AuthorizationError> {
        if cancelled {
            Err(AuthorizationError::Cancelled)
        } else if self.epoch != current {
            Err(AuthorizationError::Stale)
        } else if now
            .checked_duration_since(self.issued)
            .is_none_or(|age| age >= self.ttl)
        {
            Err(AuthorizationError::Expired)
        } else {
            Ok(())
        }
    }
}

impl<T> Approved<T> {
    pub fn data(&self) -> &T {
        &self.0.data
    }

    pub fn consume(
        self,
        current: Epoch,
        cancelled: bool,
        now: Instant,
        ttl: Duration,
    ) -> Result<T, AuthorizationError> {
        Ok(self.authorize(current, cancelled, now, ttl)?.data)
    }

    pub fn authorize(
        self,
        current: Epoch,
        cancelled: bool,
        now: Instant,
        ttl: Duration,
    ) -> Result<Execution<T>, AuthorizationError> {
        let Self(review) = self;
        let execution = Execution {
            data: review.data,
            epoch: review.epoch,
            issued: review.issued,
            ttl,
        };
        execution.check(current, cancelled, now)?;
        Ok(execution)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncertain_occupied_and_empty_slots_never_confirm_a_move() {
        for state in [State::Authorized, State::MoveIntent, State::RestoreIntent] {
            for (original, vault) in [
                (Slot::Uncertain, Slot::Matching),
                (Slot::Matching, Slot::Uncertain),
                (Slot::Matching, Slot::Matching),
                (Slot::Missing, Slot::Missing),
            ] {
                let result = reconcile(state, original, vault).unwrap();
                assert_eq!(result, State::Ambiguous);
                assert!(result.can_follow(Some(state)));
                assert!(!State::RestoreIntent.can_follow(Some(result)));
            }
        }
        assert_eq!(
            reconcile(State::Authorized, Slot::Missing, Slot::Matching),
            Some(State::Ambiguous)
        );
        assert_eq!(
            reconcile(State::Restored, Slot::Missing, Slot::Matching),
            None
        );
    }

    #[test]
    fn cancellation_expiration_and_policy_epoch_block_review_even_with_same_scan() {
        let now = Instant::now();
        let epoch = Epoch { scan: 1, policy: 1 };
        let ttl = Duration::from_secs(30);
        let approval = || Review::new("disposable", epoch, now).approve();
        assert_eq!(
            approval().consume(epoch, true, now, ttl),
            Err(AuthorizationError::Cancelled)
        );
        assert_eq!(
            approval().consume(epoch, false, now + ttl, ttl),
            Err(AuthorizationError::Expired)
        );
        assert_eq!(
            approval().consume(Epoch { policy: 3, ..epoch }, false, now, ttl),
            Err(AuthorizationError::Stale)
        );
        assert_eq!(approval().consume(epoch, false, now, ttl), Ok("disposable"));
        let execution = approval().authorize(epoch, false, now, ttl).unwrap();
        assert_eq!(
            execution.check(epoch, false, now + ttl),
            Err(AuthorizationError::Expired)
        );
        assert_eq!(
            execution.check(Epoch { scan: 2, ..epoch }, false, now),
            Err(AuthorizationError::Stale)
        );
        assert_eq!(
            execution.check(epoch, true, now),
            Err(AuthorizationError::Cancelled)
        );
    }

    #[test]
    fn native_success_and_observed_slots_must_agree() {
        use Slot::{Matching, Missing};
        assert_eq!(
            operation_outcome(State::MoveIntent, true, Missing, Matching),
            Some(State::Quarantined)
        );
        assert_eq!(
            operation_outcome(State::MoveIntent, false, Missing, Matching),
            Some(State::Ambiguous)
        );
        assert_eq!(
            operation_outcome(State::MoveIntent, true, Matching, Missing),
            Some(State::Ambiguous)
        );
        assert_eq!(
            operation_outcome(State::RestoreIntent, false, Missing, Matching),
            Some(State::RestoreFailed)
        );
        assert_eq!(
            operation_outcome(State::Quarantined, true, Matching, Missing),
            None
        );
    }
}

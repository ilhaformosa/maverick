//! State reported by a platform integration that owns its recovery journal.
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformRecoveryStatus {
    Clean,
    CleanupRequired,
    Recovering,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformRecoveryReason {
    RetainedHelperJournal,
    RollbackFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatformRecoverySnapshot {
    pub status: PlatformRecoveryStatus,
    pub reason: Option<PlatformRecoveryReason>,
    pub helper_journal_present: bool,
}

impl PlatformRecoverySnapshot {
    pub fn from_helper_state(
        helper_journal_present: bool,
        recovery_in_progress: bool,
        rollback_failed: bool,
    ) -> Result<Self> {
        if recovery_in_progress && rollback_failed {
            anyhow::bail!("platform recovery cannot be running and failed at the same time");
        }
        if !helper_journal_present && (recovery_in_progress || rollback_failed) {
            anyhow::bail!("platform recovery state requires a retained helper journal");
        }

        let (status, reason) = if !helper_journal_present {
            (PlatformRecoveryStatus::Clean, None)
        } else if recovery_in_progress {
            (
                PlatformRecoveryStatus::Recovering,
                Some(PlatformRecoveryReason::RetainedHelperJournal),
            )
        } else if rollback_failed {
            (
                PlatformRecoveryStatus::CleanupRequired,
                Some(PlatformRecoveryReason::RollbackFailed),
            )
        } else {
            (
                PlatformRecoveryStatus::CleanupRequired,
                Some(PlatformRecoveryReason::RetainedHelperJournal),
            )
        };

        let snapshot = Self {
            status,
            reason,
            helper_journal_present,
        };
        snapshot.validate()?;
        Ok(snapshot)
    }

    pub fn validate(self) -> Result<()> {
        let valid = match self.status {
            PlatformRecoveryStatus::Clean => !self.helper_journal_present && self.reason.is_none(),
            PlatformRecoveryStatus::CleanupRequired => {
                self.helper_journal_present && self.reason.is_some()
            }
            PlatformRecoveryStatus::Recovering => {
                self.helper_journal_present
                    && self.reason == Some(PlatformRecoveryReason::RetainedHelperJournal)
            }
        };
        if !valid {
            anyhow::bail!("inconsistent platform recovery snapshot");
        }
        Ok(())
    }

    pub fn connect_allowed(self) -> bool {
        self.status == PlatformRecoveryStatus::Clean
    }

    pub fn operator_action_required(self) -> bool {
        self.status == PlatformRecoveryStatus::CleanupRequired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_recovery_clean_state_allows_connect() -> Result<()> {
        let snapshot = PlatformRecoverySnapshot::from_helper_state(false, false, false)?;
        assert_eq!(snapshot.status, PlatformRecoveryStatus::Clean);
        assert_eq!(snapshot.reason, None);
        assert!(snapshot.connect_allowed());
        assert!(!snapshot.operator_action_required());
        Ok(())
    }

    #[test]
    fn retained_helper_journal_blocks_connect_without_exposing_a_path() -> Result<()> {
        let snapshot = PlatformRecoverySnapshot::from_helper_state(true, false, false)?;
        assert_eq!(snapshot.status, PlatformRecoveryStatus::CleanupRequired);
        assert_eq!(
            snapshot.reason,
            Some(PlatformRecoveryReason::RetainedHelperJournal)
        );
        assert!(!snapshot.connect_allowed());
        assert!(snapshot.operator_action_required());

        let rendered = serde_json::to_string(&snapshot)?;
        assert!(!rendered.contains('/'));
        assert!(!rendered.contains("mv1_"));
        Ok(())
    }

    #[test]
    fn platform_recovery_distinguishes_running_and_failed_rollback() -> Result<()> {
        let recovering = PlatformRecoverySnapshot::from_helper_state(true, true, false)?;
        assert_eq!(recovering.status, PlatformRecoveryStatus::Recovering);
        assert!(!recovering.operator_action_required());

        let failed = PlatformRecoverySnapshot::from_helper_state(true, false, true)?;
        assert_eq!(failed.status, PlatformRecoveryStatus::CleanupRequired);
        assert_eq!(failed.reason, Some(PlatformRecoveryReason::RollbackFailed));
        assert!(failed.operator_action_required());
        Ok(())
    }

    #[test]
    fn platform_recovery_rejects_inconsistent_helper_state() {
        assert!(PlatformRecoverySnapshot::from_helper_state(false, true, false).is_err());
        assert!(PlatformRecoverySnapshot::from_helper_state(false, false, true).is_err());
        assert!(PlatformRecoverySnapshot::from_helper_state(true, true, true).is_err());
    }
}

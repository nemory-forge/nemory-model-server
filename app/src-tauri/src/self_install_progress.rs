use serde::Serialize;

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SetupPhase {
    Preparing,
    Verifying,
    Extracting,
    Registering,
    CheckingData,
    RemovingData,
    RemovingProgram,
    FinishingRemoval,
    FetchingSignature,
    CopyingUpdate,
    VerifyingUpdate,
    ApplyingUpdate,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct SetupProgress {
    pub phase: SetupPhase,
    pub completed: Option<u64>,
    pub total: Option<u64>,
}

impl SetupProgress {
    pub fn pending(phase: SetupPhase) -> Self {
        Self { phase, completed: None, total: None }
    }

    pub fn counted(phase: SetupPhase, completed: u64, total: u64) -> Self {
        if total == 0 { return Self::pending(phase); }
        Self { phase, completed: Some(completed), total: Some(total) }
    }
}

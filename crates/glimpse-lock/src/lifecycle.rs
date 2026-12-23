use std::collections::BTreeSet;
use std::time::Duration;

use crate::auth::{Message, Verdict};

const MAX_THREADS: usize = 2;
const SLEEP_MARGIN: Duration = Duration::from_millis(500);
const DEFAULT_INHIBIT_DELAY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    CantVerify,
    NoSessionLock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    CantVerify,
    NoSessionLock,
    LockFailed,
}

impl From<Refusal> for Reason {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::CantVerify => Self::CantVerify,
            Refusal::NoSessionLock => Self::NoSessionLock,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    NotLocked(Reason),
    SuspendingUnlocked(Reason),
    PasswordExpired,
    RestoreDisabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Acquiring,
    Locked,
    Unlocking,
}

#[derive(Debug)]
pub enum Input {
    Start,
    BackendLost,
    BackendReady {
        initial_hint: Option<bool>,
        preparing_for_sleep: bool,
    },
    LockRequested,
    UnlockRequested,
    PrepareForSleep(bool),
    Locked(u64),
    Failed(u64),
    Unlocked(u64),
    Painted(u64),
    Unpainted(u64),
    SleepDeadline(u64),
    Submit,
    AuthFinished {
        attempt: u64,
        verdict: Verdict,
    },
    AuthTimedOut(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Lock(u64),
    Unlock,
    SetLockedHint(bool),
    TakeInhibitor,
    ReleaseInhibitor,
    ArmSleepDeadline(u64),
    StartAttempt(u64),
    DiscardSubmit,
    Shake,
    Notify(Notice),
    Exit(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub standalone: bool,
    pub refusal: Option<Refusal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptView {
    pub available: bool,
    pub busy: bool,
    pub message: Option<Message>,
}

pub struct Lifecycle {
    settings: Settings,
    phase: Phase,
    generation: u64,
    relock: bool,
    hint_set: Option<bool>,
    hint_replay: bool,
    painted: bool,
    sleeping: bool,
    backend_available: bool,
    sleep: Option<u64>,
    sleeps: u64,
    attempts: u64,
    current: Option<u64>,
    in_flight: BTreeSet<u64>,
    message: Option<Message>,
}

pub fn sleep_wait(inhibit_delay_max_usec: Option<u64>) -> Duration {
    inhibit_delay_max_usec
        .map_or(DEFAULT_INHIBIT_DELAY, Duration::from_micros)
        .saturating_sub(SLEEP_MARGIN)
}

impl Lifecycle {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            phase: Phase::Idle,
            generation: 0,
            relock: false,
            hint_set: None,
            hint_replay: false,
            painted: false,
            sleeping: false,
            backend_available: settings.standalone,
            sleep: None,
            sleeps: 0,
            attempts: 0,
            current: None,
            in_flight: BTreeSet::new(),
            message: None,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.phase == Phase::Idle
    }

    pub fn is_locking(&self) -> bool {
        matches!(self.phase, Phase::Acquiring | Phase::Locked)
    }

    pub fn prompt(&self) -> PromptView {
        PromptView {
            available: self.settings.refusal.is_none(),
            busy: !self.backend_available
                || self.current.is_some()
                || self.in_flight.len() >= MAX_THREADS,
            message: self.message.clone(),
        }
    }

    pub fn handle(&mut self, input: Input) -> Vec<Effect> {
        let mut effects = Vec::new();
        match input {
            Input::Start => self.start(false, &mut effects),
            Input::BackendLost => {
                if !self.settings.standalone {
                    self.backend_available = false;
                    self.current = None;
                }
            }
            Input::BackendReady {
                initial_hint,
                preparing_for_sleep,
            } => self.backend_ready(initial_hint, preparing_for_sleep, &mut effects),
            Input::LockRequested => self.lock_requested(&mut effects),
            Input::UnlockRequested => {
                tracing::info!("ignoring logind Unlock: only local authentication ends a lock");
            }
            Input::PrepareForSleep(true) => self.prepare_for_sleep(&mut effects),
            Input::PrepareForSleep(false) => self.resumed(&mut effects),
            Input::Locked(generation) => self.locked(generation, &mut effects),
            Input::Failed(generation) => self.failed(generation, &mut effects),
            Input::Unlocked(generation) => self.unlocked(generation, &mut effects),
            Input::Painted(generation) => self.painted(generation, &mut effects),
            Input::Unpainted(generation) => {
                if generation == self.generation {
                    self.painted = false;
                }
            }
            Input::SleepDeadline(token) => {
                if self.sleep == Some(token) {
                    tracing::warn!("the lock did not paint before the sleep deadline");
                    self.sleep = None;
                    effects.push(Effect::ReleaseInhibitor);
                }
            }
            Input::Submit => self.submit(&mut effects),
            Input::AuthFinished { attempt, verdict } => {
                self.finished(attempt, verdict, &mut effects);
            }
            Input::AuthTimedOut(attempt) => {
                if self.current == Some(attempt) {
                    tracing::warn!(attempt, "authentication timed out; abandoning its thread");
                    self.current = None;
                    self.message = Some(Message::TimedOut);
                }
            }
        }
        effects
    }

    fn start(&mut self, locked_hint: bool, effects: &mut Vec<Effect>) {
        if self.settings.standalone {
            if self.phase != Phase::Idle {
                return;
            }
            match self.settings.refusal {
                Some(refusal) => {
                    effects.push(Effect::Notify(Notice::NotLocked(refusal.into())));
                    effects.push(Effect::Exit(false));
                }
                None => self.lock(effects),
            }
            return;
        }
        if self.inhibits() {
            effects.push(Effect::TakeInhibitor);
        }
        if locked_hint
            && self.phase == Phase::Idle
            && self.settings.refusal != Some(Refusal::NoSessionLock)
        {
            tracing::warn!("LockedHint is set at start; re-acquiring the lock");
            self.lock(effects);
        }
    }

    fn backend_ready(
        &mut self,
        initial_hint: Option<bool>,
        preparing: bool,
        effects: &mut Vec<Effect>,
    ) {
        self.backend_available = true;
        if let Some(hint) = initial_hint {
            self.start(hint, effects);
        }
        let was_sleeping = self.sleeping;
        if preparing {
            if !self.sleeping {
                self.prepare_for_sleep(effects);
            }
            if initial_hint.is_none() && self.inhibits() {
                if self.sleep.is_some() {
                    effects.push(Effect::TakeInhibitor);
                } else if was_sleeping {
                    effects.push(Effect::ReleaseInhibitor);
                }
            }
        } else if initial_hint.is_none() || self.sleeping {
            self.resumed(effects);
        }
        if !self.settings.standalone
            && let Some(locked) = self.hint_set
        {
            if self.phase == Phase::Acquiring {
                self.hint_replay = locked;
            } else {
                self.hint_replay = false;
                effects.push(Effect::SetLockedHint(locked));
            }
        }
    }

    fn lock_requested(&mut self, effects: &mut Vec<Effect>) {
        match self.phase {
            Phase::Idle => match self.settings.refusal {
                Some(refusal) => {
                    tracing::error!(?refusal, "refusing to lock");
                    effects.push(Effect::Notify(Notice::NotLocked(refusal.into())));
                }
                None => self.lock(effects),
            },
            Phase::Unlocking => self.relock = true,
            Phase::Acquiring | Phase::Locked => {}
        }
    }

    fn prepare_for_sleep(&mut self, effects: &mut Vec<Effect>) {
        if self.settings.standalone {
            return;
        }
        if let Some(refusal) = self.settings.refusal {
            if self.phase == Phase::Idle {
                tracing::error!(?refusal, "suspending unlocked");
                effects.push(Effect::Notify(Notice::SuspendingUnlocked(refusal.into())));
            }
            return;
        }
        self.sleeping = true;
        self.current = None;
        match self.phase {
            Phase::Locked if self.painted => {
                effects.push(Effect::ReleaseInhibitor);
                return;
            }
            Phase::Idle => self.lock(effects),
            Phase::Unlocking => self.relock = true,
            Phase::Acquiring | Phase::Locked => {}
        }
        self.sleeps += 1;
        self.sleep = Some(self.sleeps);
        effects.push(Effect::ArmSleepDeadline(self.sleeps));
    }

    fn resumed(&mut self, effects: &mut Vec<Effect>) {
        self.sleeping = false;
        self.sleep = None;
        if self.inhibits() {
            effects.push(Effect::TakeInhibitor);
        }
    }

    fn locked(&mut self, generation: u64, effects: &mut Vec<Effect>) {
        if generation != self.generation || self.phase != Phase::Acquiring {
            return;
        }
        self.phase = Phase::Locked;
        self.set_hint(true, effects);
        if self.painted {
            self.release_sleep(effects);
        }
    }

    fn painted(&mut self, generation: u64, effects: &mut Vec<Effect>) {
        if generation != self.generation || !matches!(self.phase, Phase::Acquiring | Phase::Locked)
        {
            return;
        }
        self.painted = true;
        if self.phase == Phase::Locked {
            self.release_sleep(effects);
        }
    }

    fn failed(&mut self, generation: u64, effects: &mut Vec<Effect>) {
        if generation != self.generation || self.phase != Phase::Acquiring {
            return;
        }
        tracing::error!("the compositor refused the session lock");
        self.phase = Phase::Idle;
        self.current = None;
        self.set_hint(false, effects);
        effects.push(Effect::Notify(Notice::NotLocked(Reason::LockFailed)));
        self.release_sleep(effects);
        if self.settings.standalone {
            effects.push(Effect::Exit(false));
        }
    }

    fn unlocked(&mut self, generation: u64, effects: &mut Vec<Effect>) {
        if generation != self.generation {
            return;
        }
        match self.phase {
            Phase::Idle => {}
            Phase::Unlocking => {
                self.phase = Phase::Idle;
                self.set_hint(false, effects);
                if self.inhibits() {
                    effects.push(Effect::TakeInhibitor);
                }
                if self.settings.standalone {
                    effects.push(Effect::Exit(true));
                } else if std::mem::take(&mut self.relock) || self.sleeping {
                    self.lock(effects);
                }
            }
            Phase::Acquiring | Phase::Locked => {
                tracing::error!("the session was unlocked without authentication; locking again");
                self.lock(effects);
            }
        }
    }

    fn submit(&mut self, effects: &mut Vec<Effect>) {
        let prompt = self.prompt();
        if self.phase != Phase::Locked || self.sleeping || !prompt.available || prompt.busy {
            effects.push(Effect::DiscardSubmit);
            return;
        }
        self.attempts += 1;
        self.current = Some(self.attempts);
        self.in_flight.insert(self.attempts);
        self.message = None;
        effects.push(Effect::StartAttempt(self.attempts));
    }

    fn finished(&mut self, attempt: u64, verdict: Verdict, effects: &mut Vec<Effect>) {
        self.in_flight.remove(&attempt);
        if self.current != Some(attempt) || !self.backend_available {
            tracing::debug!(attempt, "discarding the result of a stale attempt");
            return;
        }
        self.current = None;
        match verdict {
            Verdict::Unlock { password_expired } if self.phase == Phase::Locked => {
                self.phase = Phase::Unlocking;
                effects.push(Effect::Unlock);
                if password_expired {
                    effects.push(Effect::Notify(Notice::PasswordExpired));
                }
            }
            Verdict::Unlock { .. } => {}
            Verdict::Refused { message, shake } => {
                self.message = Some(message);
                if shake {
                    effects.push(Effect::Shake);
                }
            }
        }
    }

    fn lock(&mut self, effects: &mut Vec<Effect>) {
        self.generation += 1;
        self.phase = Phase::Acquiring;
        self.painted = false;
        self.current = None;
        self.message =
            (self.settings.refusal == Some(Refusal::CantVerify)).then_some(Message::ConsoleOnly);
        effects.push(Effect::Lock(self.generation));
    }

    fn release_sleep(&mut self, effects: &mut Vec<Effect>) {
        if self.sleep.take().is_some() {
            effects.push(Effect::ReleaseInhibitor);
        }
    }

    fn set_hint(&mut self, locked: bool, effects: &mut Vec<Effect>) {
        if self.settings.standalone
            || (!self.hint_replay && self.hint_set.unwrap_or(false) == locked)
        {
            return;
        }
        self.hint_replay = false;
        self.hint_set = Some(locked);
        effects.push(Effect::SetLockedHint(locked));
    }

    fn inhibits(&self) -> bool {
        !self.settings.standalone && self.settings.refusal.is_none()
    }
}

#[cfg(test)]
#[path = "../tests/unit/lifecycle/mod.rs"]
pub(crate) mod tests;

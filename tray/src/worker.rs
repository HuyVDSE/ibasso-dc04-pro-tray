use hidapi::HidApi;
use ibasso_dc04_pro::dc04::{
    Balance, DacSetting, Device, DigitalFilter, EcoMode, Error, GainLevel, MAX_TARGET, MIN_TARGET,
    OutputMode, SettingKind, VolumeReading,
};
use std::{
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(350);
const RETRY: Duration = Duration::from_millis(650);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Reading,
    Offline,
    Multiple,
    Unavailable,
    Sync,
    Read(VolumeReading),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BalanceState {
    /// Derived from the latest readback (or the remembered balance it matches).
    Known(Balance),
    /// The readback does not identify one balance. Volume is locked until the user picks one.
    Unknown,
    /// A two-channel write failed part way and the readback does not prove the outcome.
    /// Volume is locked until the user picks a balance.
    NeedsSync,
}

#[derive(Clone, Copy)]
pub struct Snapshot {
    pub epoch: u64,
    pub status: Status,
    pub requested: Option<u8>,
    pub balance: BalanceState,
    pub requested_balance: Option<Balance>,
}

impl Snapshot {
    pub fn adjustable(self) -> bool {
        matches!(
            self.status,
            Status::Read(reading) if (MIN_TARGET..=MAX_TARGET).contains(&reading.step())
        ) && matches!(self.balance, BalanceState::Known(_))
    }

    pub fn balance_adjustable(self) -> bool {
        matches!(
            self.status,
            Status::Read(reading) if (MIN_TARGET..=MAX_TARGET).contains(&reading.step())
        ) && self.requested_balance.is_none()
    }
}

/// The last setting of each kind that received both matching replies in this session.
/// These are values the app sent, not DAC readback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LastSent {
    gain: Option<GainLevel>,
    output: Option<OutputMode>,
    filter: Option<DigitalFilter>,
    eco: Option<EcoMode>,
}

impl LastSent {
    pub fn get(&self, kind: SettingKind) -> Option<DacSetting> {
        match kind {
            SettingKind::Gain => self.gain.map(DacSetting::Gain),
            SettingKind::OutputMode => self.output.map(DacSetting::OutputMode),
            SettingKind::Filter => self.filter.map(DacSetting::Filter),
            SettingKind::EcoMode => self.eco.map(DacSetting::EcoMode),
        }
    }

    pub fn record(&mut self, setting: DacSetting) {
        match setting {
            DacSetting::Gain(level) => self.gain = Some(level),
            DacSetting::OutputMode(mode) => self.output = Some(mode),
            DacSetting::Filter(filter) => self.filter = Some(filter),
            DacSetting::EcoMode(mode) => self.eco = Some(mode),
        }
    }
}

pub struct SettingsSnapshot {
    pub epoch: u64,
    pub status: Status,
    pub requested: Option<DacSetting>,
    pub last_sent: LastSent,
    pub error: Option<(SettingKind, String)>,
}

impl SettingsSnapshot {
    pub fn can_set(&self) -> bool {
        matches!(self.status, Status::Read(_)) && self.requested.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NudgeOutcome {
    /// DAC readback after the write (or after the read when already at the edge).
    Confirmed(u8),
    /// Channels are unbalanced or outside 1–99; nothing was written.
    Locked,
    /// The nudge transaction failed; carries the error text.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NudgeFeedback {
    /// Increments for every published outcome so the UI can show each one once.
    pub seq: u64,
    pub outcome: NudgeOutcome,
}

/// Everything the UI renders, taken under one lock so all parts share one epoch.
pub struct View {
    pub volume: Snapshot,
    pub settings: SettingsSnapshot,
    pub last_error: Option<String>,
    pub nudge: Option<NudgeFeedback>,
}

#[derive(Default)]
struct SettingsState {
    pending: Option<DacSetting>,
    requested: Option<DacSetting>,
    last_sent: LastSent,
    error: Option<(SettingKind, String)>,
}

struct State {
    snapshot: Snapshot,
    settings: SettingsState,
    last_error: Option<String>,
    pending: Option<u8>,
    pending_balance: Option<Balance>,
    pending_nudge: i32,
    balance_hint: Option<Balance>,
    unsettled: Option<Balance>,
    nudge_seq: u64,
    nudge: Option<NudgeFeedback>,
    visible: bool,
    refresh: bool,
    stop: bool,
}

impl State {
    fn new() -> Self {
        Self {
            snapshot: Snapshot {
                epoch: 0,
                status: Status::Reading,
                requested: None,
                balance: BalanceState::Unknown,
                requested_balance: None,
            },
            settings: SettingsState::default(),
            last_error: None,
            pending: None,
            pending_balance: None,
            pending_nudge: 0,
            balance_hint: None,
            unsettled: None,
            nudge_seq: 0,
            nudge: None,
            visible: false,
            refresh: false,
            stop: false,
        }
    }

    fn invalidate(&mut self, status: Status) {
        self.invalidate_volume(status);
        self.settings.pending = None;
        self.settings.requested = None;
        self.settings.last_sent = LastSent::default();
        // Keep the previous write error available after reconnect or a successful read.
    }

    fn invalidate_volume(&mut self, status: Status) {
        self.snapshot.epoch += 1;
        self.snapshot.status = status;
        self.snapshot.requested = None;
        self.snapshot.balance = BalanceState::Unknown;
        self.snapshot.requested_balance = None;
        self.pending = None;
        self.pending_balance = None;
        self.pending_nudge = 0;
    }

    fn settings_snapshot(&self) -> SettingsSnapshot {
        SettingsSnapshot {
            epoch: self.snapshot.epoch,
            status: self.snapshot.status,
            requested: self.settings.requested,
            last_sent: self.settings.last_sent,
            error: self.settings.error.clone(),
        }
    }

    fn view(&self) -> View {
        View {
            volume: self.snapshot,
            settings: self.settings_snapshot(),
            last_error: self.last_error.clone(),
            nudge: self.nudge.clone(),
        }
    }

    /// Pick the next transaction for the worker, or say how long to wait.
    /// `epoch` is the session the worker's handle belongs to.
    fn next(&mut self, epoch: &mut u64, has_device: bool, now: Instant, due: Instant) -> Next {
        if self.stop {
            return Next::Stop;
        }
        if *epoch != self.snapshot.epoch {
            // An explicit rescan invalidates the handle even if the same path reappears.
            *epoch = self.snapshot.epoch;
            return Next::Run(Work::Open);
        }
        if !has_device {
            // Writes are only accepted while a handle is open. If one is still queued,
            // drop it so a later handle in this epoch never sends it.
            self.pending = None;
            self.pending_balance = None;
            self.pending_nudge = 0;
            self.snapshot.requested = None;
            self.snapshot.requested_balance = None;
            self.settings.pending = None;
            self.settings.requested = None;
            return if now >= due {
                Next::Run(Work::Open)
            } else {
                Next::Wait(Some(due - now))
            };
        }
        if let Some(setting) = self.settings.pending.take() {
            return Next::Run(Work::WriteSetting(setting));
        }
        if let Some(balance) = self.pending_balance.take() {
            return Next::Run(Work::SetBalance(balance));
        }
        if let Some(step) = self.pending.take() {
            if let BalanceState::Known(balance) = self.snapshot.balance {
                return Next::Run(Work::Write(step, balance));
            }
            self.snapshot.requested = None;
        }
        if self.pending_nudge != 0 {
            let delta = self.pending_nudge;
            self.pending_nudge = 0;
            return Next::Run(Work::Nudge(delta, self.balance_hint));
        }
        if !self.visible {
            return Next::Wait(None);
        }
        if self.refresh || now >= due {
            self.refresh = false;
            return Next::Run(Work::Read);
        }
        Next::Wait(Some(due - now))
    }

    fn submit_setting(&mut self, epoch: u64, setting: DacSetting) -> bool {
        if self.stop
            || self.snapshot.epoch != epoch
            || !matches!(self.snapshot.status, Status::Read(_))
            || self.settings.requested.is_some()
        {
            return false;
        }
        self.settings.pending = Some(setting);
        self.settings.requested = Some(setting);
        self.settings.error = None;
        true
    }

    fn active(&self, epoch: u64) -> bool {
        !self.stop && self.snapshot.epoch == epoch
    }

    fn complete(&mut self, epoch: u64, work: Work, result: Result<Completed, Error>) -> bool {
        if !self.active(epoch) {
            return false;
        }
        match result {
            Ok(Completed::Volume(reading)) | Ok(Completed::VolumeWritten(reading, _)) => {
                let written_balance = match (&result, work) {
                    (Ok(Completed::VolumeWritten(_, balance)), _) => Some(*balance),
                    (_, Work::Write(_, balance) | Work::SetBalance(balance)) => Some(balance),
                    _ => None,
                };
                self.last_error = None;
                if let Some(balance) = written_balance {
                    self.balance_hint = Some(balance);
                    self.unsettled = None;
                }
                if matches!(work, Work::SetBalance(_)) {
                    self.snapshot.requested_balance = None;
                }
                self.confirm(reading);
                if matches!(work, Work::Open) {
                    self.refresh = false;
                }
                if matches!(work, Work::Nudge(_, _)) {
                    let outcome = if self.snapshot.adjustable() {
                        NudgeOutcome::Confirmed(reading.step())
                    } else {
                        NudgeOutcome::Locked
                    };
                    self.record_nudge(outcome);
                }
            }
            Ok(Completed::Setting(setting)) => {
                self.settings.requested = None;
                self.settings.last_sent.record(setting);
            }
            Err(error) => {
                if write_may_have_sent(&error)
                    && let Some(balance) = unsettled_balance(work, &error)
                {
                    self.unsettled = Some(balance);
                }
                let detail = error.to_string();
                if let Work::WriteSetting(setting) = work {
                    self.settings.error = Some((setting.kind(), detail.clone()));
                }
                if matches!(work, Work::Nudge(_, _)) {
                    self.record_nudge(NudgeOutcome::Failed(detail.clone()));
                }
                self.last_error = Some(detail);
                let status = match error {
                    Error::NoDevice => Status::Offline,
                    Error::MultipleDevices => Status::Multiple,
                    _ if !matches!(work, Work::Open) || self.snapshot.status == Status::Sync => {
                        Status::Sync
                    }
                    _ => Status::Unavailable,
                };
                self.invalidate(status);
            }
        }
        true
    }

    fn record_nudge(&mut self, outcome: NudgeOutcome) {
        self.nudge_seq += 1;
        self.nudge = Some(NudgeFeedback {
            seq: self.nudge_seq,
            outcome,
        });
    }

    fn submit(&mut self, epoch: u64, step: u8) -> bool {
        if self.stop
            || self.snapshot.epoch != epoch
            || !self.snapshot.adjustable()
            || !(MIN_TARGET..=MAX_TARGET).contains(&step)
        {
            return false;
        }
        self.pending = Some(step);
        self.pending_nudge = 0;
        self.snapshot.requested = Some(step);
        true
    }

    fn submit_balance(&mut self, epoch: u64, balance: Balance) -> bool {
        if self.stop || self.snapshot.epoch != epoch || !self.snapshot.balance_adjustable() {
            return false;
        }
        self.pending_balance = Some(balance);
        self.snapshot.requested_balance = Some(balance);
        true
    }

    fn nudge(&mut self, epoch: u64, delta: i32) -> bool {
        if self.stop
            || self.snapshot.epoch != epoch
            || delta == 0
            || !matches!(self.snapshot.status, Status::Read(_))
        {
            return false;
        }
        if let Some(step) = self.pending {
            let target = i32::from(step)
                .saturating_add(delta)
                .clamp(i32::from(MIN_TARGET), i32::from(MAX_TARGET)) as u8;
            self.pending = Some(target);
            self.snapshot.requested = Some(target);
            return true;
        }
        self.pending_nudge = self.pending_nudge.saturating_add(delta).clamp(-98, 98);
        true
    }

    fn confirm(&mut self, reading: VolumeReading) {
        let was_adjustable = self.snapshot.adjustable();
        let balance = resolve_balance(reading, self.balance_hint, self.unsettled);
        if let BalanceState::Known(known) = balance {
            self.balance_hint = Some(known);
            self.unsettled = None;
        }
        self.snapshot.status = Status::Read(reading);
        self.snapshot.balance = balance;
        if was_adjustable && !self.snapshot.adjustable() {
            // A balance/limit change invalidates slider input on this same HID handle.
            self.invalidate_volume(Status::Read(reading));
            self.snapshot.balance = balance;
        } else if self.pending.is_none() {
            self.snapshot.requested = None;
        }
    }
}

pub struct Worker {
    shared: Arc<(Mutex<State>, Condvar)>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(notify: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let shared = Arc::new((Mutex::new(State::new()), Condvar::new()));
        let for_thread = shared.clone();
        let thread = thread::Builder::new()
            .name("dc04-hid".into())
            .spawn(move || run(&for_thread, notify))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    pub fn view(&self) -> View {
        self.shared.0.lock().unwrap().view()
    }

    pub fn submit_setting(&self, epoch: u64, setting: DacSetting) -> bool {
        let accepted = self.shared.0.lock().unwrap().submit_setting(epoch, setting);
        if accepted {
            self.shared.1.notify_one();
        }
        accepted
    }

    pub fn rescan(&self) {
        self.shared.0.lock().unwrap().invalidate(Status::Reading);
        self.shared.1.notify_one();
    }

    pub fn visible(&self, visible: bool) {
        let mut state = self.shared.0.lock().unwrap();
        state.visible = visible;
        state.refresh = visible;
        self.shared.1.notify_one();
    }

    pub fn submit(&self, epoch: u64, step: u8) -> bool {
        let accepted = self.shared.0.lock().unwrap().submit(epoch, step);
        if accepted {
            self.shared.1.notify_one();
        }
        accepted
    }

    pub fn submit_balance(&self, epoch: u64, balance: Balance) -> bool {
        let accepted = self.shared.0.lock().unwrap().submit_balance(epoch, balance);
        if accepted {
            self.shared.1.notify_one();
        }
        accepted
    }

    pub fn nudge(&self, epoch: u64, delta: i32) -> bool {
        let accepted = self.shared.0.lock().unwrap().nudge(epoch, delta);
        if accepted {
            self.shared.1.notify_one();
        }
        accepted
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().stop = true;
        self.shared.1.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Open,
    Read,
    Write(u8, Balance),
    SetBalance(Balance),
    Nudge(i32, Option<Balance>),
    WriteSetting(DacSetting),
}

enum Completed {
    Volume(VolumeReading),
    VolumeWritten(VolumeReading, Balance),
    Setting(DacSetting),
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Stop,
    Run(Work),
    /// Wait for a wake-up, with a timeout when one is due.
    Wait(Option<Duration>),
}

fn resolve_balance(
    reading: VolumeReading,
    hint: Option<Balance>,
    unsettled: Option<Balance>,
) -> BalanceState {
    let resolved = reading.balance_with_hint(hint);
    if let Some(expected) = unsettled {
        if resolved == Some(expected) {
            BalanceState::Known(expected)
        } else {
            BalanceState::NeedsSync
        }
    } else {
        match resolved {
            Some(balance) => BalanceState::Known(balance),
            None => BalanceState::Unknown,
        }
    }
}

fn write_may_have_sent(error: &Error) -> bool {
    matches!(
        error,
        Error::VolumeWriteUnknown { .. }
            | Error::ReadBackUnknown(_)
            | Error::UnexpectedReadBack { .. }
            | Error::SessionEnded
    )
}

fn unsettled_balance(work: Work, error: &Error) -> Option<Balance> {
    match work {
        Work::Write(_, balance) | Work::SetBalance(balance) => Some(balance),
        Work::Nudge(_, hint) => match error {
            Error::UnexpectedReadBack { expected, .. } => expected.balance_with_hint(hint).or(hint),
            _ => hint,
        },
        Work::Open | Work::Read | Work::WriteSetting(_) => None,
    }
}

fn nudge_target(
    reading: VolumeReading,
    delta: i32,
    hint: Option<Balance>,
) -> Option<(u8, Balance)> {
    if !(MIN_TARGET..=MAX_TARGET).contains(&reading.step()) {
        return None;
    }
    let balance = reading.balance_with_hint(hint)?;
    let target = i32::from(reading.step())
        .saturating_add(delta)
        .clamp(i32::from(MIN_TARGET), i32::from(MAX_TARGET)) as u8;
    Some((target, balance))
}

fn run((lock, wake): &(Mutex<State>, Condvar), notify: impl Fn()) {
    let mut device: Option<Device> = None;
    let mut epoch = 0;
    let mut due = Instant::now();
    loop {
        let work = {
            let mut state = lock.lock().unwrap();
            loop {
                state = match state.next(&mut epoch, device.is_some(), Instant::now(), due) {
                    Next::Stop => return,
                    Next::Run(work) => break work,
                    Next::Wait(Some(timeout)) => wake.wait_timeout(state, timeout).unwrap().0,
                    Next::Wait(None) => wake.wait(state).unwrap(),
                };
            }
        };

        let active = || lock.lock().unwrap().active(epoch);
        let result = match (work, device.as_ref()) {
            // `next` only picks these with an open handle. Never send a report without one.
            (
                Work::Read
                | Work::Write(_, _)
                | Work::SetBalance(_)
                | Work::Nudge(_, _)
                | Work::WriteSetting(_),
                None,
            ) => Err(Error::SessionEnded),
            (Work::Open, _) => {
                device = None;
                HidApi::new()
                    .map_err(|source| Error::Hid {
                        operation: "enumerating HID devices",
                        source,
                    })
                    .and_then(|api| Device::open(&api))
                    .and_then(|opened| {
                        let reading = opened.volume_reading()?;
                        device = Some(opened);
                        Ok(Completed::Volume(reading))
                    })
            }
            (Work::Read, Some(device)) => device.volume_reading().map(Completed::Volume),
            (Work::Write(step, balance), Some(device)) => device
                .set_levels(
                    step,
                    balance,
                    |before| before.balance_with_hint(Some(balance)) == Some(balance),
                    active,
                )
                .map(|reading| Completed::VolumeWritten(reading, balance)),
            (Work::SetBalance(balance), Some(device)) => device
                .set_balance(balance, active)
                .map(|reading| Completed::VolumeWritten(reading, balance)),
            (Work::Nudge(delta, hint), Some(device)) => {
                device.volume_reading().and_then(|reading| {
                    match nudge_target(reading, delta, hint) {
                        Some((target, balance)) if target != reading.step() => device
                            .set_levels(target, balance, |before| before == reading, active)
                            .map(|reading| Completed::VolumeWritten(reading, balance)),
                        _ => Ok(Completed::Volume(reading)),
                    }
                })
            }
            (Work::WriteSetting(setting), Some(device)) => device
                .set_setting(setting, active, |_, _| {})
                .map(|()| Completed::Setting(setting)),
        };

        let close = result.is_err();
        {
            let mut state = lock.lock().unwrap();
            if !state.complete(epoch, work, result) {
                continue;
            }
            epoch = state.snapshot.epoch;
            // A failed transaction gets a fresh handle after a quiet period.
            due = Instant::now() + if close { RETRY } else { POLL };
        }
        notify();
        if close {
            device = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(state: &mut State) {
        state.confirm(VolumeReading {
            reg_10: 0x5c,
            reg_11: 0x5c,
        });
    }

    #[test]
    fn scheduler_reopens_on_epoch_change_and_stops_first() {
        let now = Instant::now();
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);
        state.invalidate(Status::Reading);
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Open)
        );
        assert_eq!(epoch, 1);

        state.stop = true;
        state.invalidate(Status::Reading);
        assert_eq!(state.next(&mut epoch, true, now, now), Next::Stop);
        assert_eq!(epoch, 1);
    }

    #[test]
    fn scheduler_without_a_handle_waits_then_opens_and_never_writes() {
        let now = Instant::now();
        let due = now + RETRY;
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);
        assert!(state.submit(0, 29));
        assert!(state.submit_setting(0, DacSetting::Filter(DigitalFilter::Nos)));

        assert_eq!(
            state.next(&mut epoch, false, now, due),
            Next::Wait(Some(RETRY))
        );
        // A queued write is dropped rather than sent on a later handle.
        assert_eq!(state.pending, None);
        assert_eq!(state.snapshot.requested, None);
        assert_eq!(state.settings.pending, None);
        assert_eq!(state.settings.requested, None);
        assert_eq!(
            state.next(&mut epoch, false, due, due),
            Next::Run(Work::Open)
        );
        assert_eq!(epoch, 0);
    }

    #[test]
    fn scheduler_runs_setting_then_volume_write_before_polling() {
        let now = Instant::now();
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);
        state.visible = true;
        let nos = DacSetting::Filter(DigitalFilter::Nos);
        assert!(state.submit(0, 29));
        assert!(state.submit_setting(0, nos));

        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::WriteSetting(nos))
        );
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Write(29, Balance::CENTER))
        );
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Read)
        );
    }

    #[test]
    fn scheduler_polls_only_while_visible() {
        let now = Instant::now();
        let due = now + POLL;
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);

        assert_eq!(state.next(&mut epoch, true, due, due), Next::Wait(None));

        state.visible = true;
        state.refresh = true;
        assert_eq!(
            state.next(&mut epoch, true, now, due),
            Next::Run(Work::Read)
        );
        assert!(!state.refresh);
        assert_eq!(
            state.next(&mut epoch, true, now, due),
            Next::Wait(Some(POLL))
        );
        assert_eq!(
            state.next(&mut epoch, true, due, due),
            Next::Run(Work::Read)
        );
    }

    #[test]
    fn view_reads_volume_settings_and_error_from_one_state() {
        let mut state = State::new();
        ready(&mut state);
        let gain = DacSetting::Gain(GainLevel::Low);
        assert!(state.submit_setting(0, gain));
        assert!(state.complete(0, Work::WriteSetting(gain), Err(Error::Timeout)));

        let view = state.view();
        assert_eq!(view.volume.epoch, view.settings.epoch);
        assert_eq!(view.volume.status, view.settings.status);
        assert_eq!(view.volume.status, Status::Sync);
        assert!(view.last_error.is_some());
        assert_eq!(
            view.settings.error.map(|(kind, _)| kind),
            Some(SettingKind::Gain)
        );
    }

    #[test]
    fn last_sent_records_each_kind_separately() {
        let mut last = LastSent::default();
        last.record(DacSetting::Gain(GainLevel::High));
        last.record(DacSetting::Filter(DigitalFilter::Slow));
        last.record(DacSetting::Gain(GainLevel::Low));
        last.record(DacSetting::EcoMode(EcoMode::On));
        assert_eq!(
            last.get(SettingKind::Gain),
            Some(DacSetting::Gain(GainLevel::Low))
        );
        assert_eq!(last.get(SettingKind::OutputMode), None);
        assert_eq!(
            last.get(SettingKind::Filter),
            Some(DacSetting::Filter(DigitalFilter::Slow))
        );
        assert_eq!(
            last.get(SettingKind::EcoMode),
            Some(DacSetting::EcoMode(EcoMode::On))
        );
    }

    #[test]
    fn gain_lifecycle_tracks_requests_and_only_records_completed_writes() {
        let mut state = State::new();
        assert!(!state.settings_snapshot().can_set());
        assert!(!state.submit_setting(0, DacSetting::Gain(GainLevel::High)));
        ready(&mut state);
        let initial = state.settings_snapshot();
        assert!(initial.can_set());
        assert_eq!(initial.last_sent.get(SettingKind::Gain), None);
        assert_eq!(state.settings.pending, None);

        assert!(state.submit_setting(0, DacSetting::Gain(GainLevel::Mid)));
        assert_eq!(
            state.settings.pending.take(),
            Some(DacSetting::Gain(GainLevel::Mid))
        );
        let sending = state.settings_snapshot();
        assert_eq!(sending.requested, Some(DacSetting::Gain(GainLevel::Mid)));
        assert_eq!(sending.last_sent.get(SettingKind::Gain), None);
        assert!(!sending.can_set());
        assert!(!state.submit_setting(0, DacSetting::Gain(GainLevel::Low)));
        assert!(state.complete(
            0,
            Work::WriteSetting(DacSetting::Gain(GainLevel::Mid)),
            Ok(Completed::Setting(DacSetting::Gain(GainLevel::Mid))),
        ));
        let sent = state.settings_snapshot();
        assert!(sent.can_set());
        assert_eq!(sent.requested, None);
        assert_eq!(
            sent.last_sent.get(SettingKind::Gain),
            Some(DacSetting::Gain(GainLevel::Mid))
        );

        // Volume changes and polling on the same handle leave gain history intact.
        state.confirm(VolumeReading {
            reg_10: 0x50,
            reg_11: 0x5c,
        });
        assert!(!state.snapshot.adjustable());
        assert!(state.settings_snapshot().can_set());
        assert_eq!(
            state.settings_snapshot().last_sent.get(SettingKind::Gain),
            Some(DacSetting::Gain(GainLevel::Mid))
        );
        ready(&mut state);
        assert_eq!(
            state.settings_snapshot().last_sent.get(SettingKind::Gain),
            Some(DacSetting::Gain(GainLevel::Mid))
        );
    }

    #[test]
    fn partial_gain_failure_clears_request_and_retains_error_after_recovery() {
        let mut state = State::new();
        ready(&mut state);
        assert!(state.submit_setting(0, DacSetting::Gain(GainLevel::Low)));
        assert_eq!(
            state.settings.pending.take(),
            Some(DacSetting::Gain(GainLevel::Low))
        );
        state.complete(
            0,
            Work::WriteSetting(DacSetting::Gain(GainLevel::Low)),
            Ok(Completed::Setting(DacSetting::Gain(GainLevel::Low))),
        );
        assert!(state.submit_setting(0, DacSetting::Gain(GainLevel::High)));
        assert_eq!(
            state.settings.pending.take(),
            Some(DacSetting::Gain(GainLevel::High))
        );
        assert!(state.complete(
            0,
            Work::WriteSetting(DacSetting::Gain(GainLevel::High)),
            Err(Error::SettingWriteUnknown {
                setting: DacSetting::Gain(GainLevel::High),
                command: 0x16,
                address: 0x62,
                previous_reply: Some((0x15, 0x60)),
                source: Box::new(Error::Timeout),
            }),
        ));
        let failed = state.settings_snapshot();
        assert_eq!(failed.status, Status::Sync);
        assert!(!failed.can_set());
        assert_eq!(failed.requested, None);
        assert_eq!(failed.last_sent.get(SettingKind::Gain), None);
        let (kind, detail) = failed.error.unwrap();
        assert_eq!(kind, SettingKind::Gain);
        assert!(detail.contains("Gain outcome unknown"));
        assert!(detail.contains("First report (command 0x15, DAC 0x60) received a matching reply"));
        assert_eq!(state.settings.pending, None);

        assert!(state.complete(
            failed.epoch,
            Work::Open,
            Ok(Completed::Volume(VolumeReading {
                reg_10: 0x5c,
                reg_11: 0x5c
            })),
        ));
        let recovered = state.settings_snapshot();
        assert!(recovered.can_set());
        assert_eq!(recovered.error, Some((SettingKind::Gain, detail)));
        assert!(state.last_error.is_none());
        assert!(state.submit_setting(recovered.epoch, DacSetting::Gain(GainLevel::Mid)));
        assert!(state.settings_snapshot().error.is_none());
    }

    #[test]
    fn reconnect_drops_queued_gain_and_rejects_a_late_result_during_new_write() {
        let mut state = State::new();
        ready(&mut state);
        assert!(state.submit_setting(0, DacSetting::Gain(GainLevel::High)));
        state.invalidate(Status::Reading);
        assert_eq!(state.settings.pending, None);
        assert!(!state.settings_snapshot().can_set());

        ready(&mut state);
        assert!(state.submit_setting(1, DacSetting::Gain(GainLevel::Low)));
        assert_eq!(
            state.settings.pending.take(),
            Some(DacSetting::Gain(GainLevel::Low))
        );
        state.complete(
            1,
            Work::WriteSetting(DacSetting::Gain(GainLevel::Low)),
            Ok(Completed::Setting(DacSetting::Gain(GainLevel::Low))),
        );
        assert!(state.submit_setting(1, DacSetting::Gain(GainLevel::High)));
        assert_eq!(
            state.settings.pending.take(),
            Some(DacSetting::Gain(GainLevel::High))
        );
        state.invalidate(Status::Reading);
        assert!(!state.active(1));
        assert_eq!(
            state.settings_snapshot().last_sent.get(SettingKind::Gain),
            None
        );
        assert_eq!(state.settings_snapshot().requested, None);
        ready(&mut state);
        assert!(!state.submit_setting(1, DacSetting::Gain(GainLevel::High)));
        assert!(state.submit_setting(2, DacSetting::Gain(GainLevel::Mid)));
        for late in [
            Ok(Completed::Setting(DacSetting::Gain(GainLevel::High))),
            Err(Error::Timeout),
        ] {
            assert!(!state.complete(
                1,
                Work::WriteSetting(DacSetting::Gain(GainLevel::High)),
                late,
            ));
        }
        let current = state.settings_snapshot();
        assert_eq!(current.requested, Some(DacSetting::Gain(GainLevel::Mid)));
        assert_eq!(current.last_sent.get(SettingKind::Gain), None);
        assert!(current.error.is_none());
        assert!(!current.can_set());
        assert_eq!(
            state.settings.pending,
            Some(DacSetting::Gain(GainLevel::Mid))
        );
    }

    #[test]
    fn rejects_output_mode_while_gain_write_is_requested() {
        let mut state = State::new();
        ready(&mut state);
        assert!(state.submit_setting(0, DacSetting::Gain(GainLevel::High)));
        assert!(!state.settings_snapshot().can_set());
        assert!(!state.submit_setting(0, DacSetting::OutputMode(OutputMode::Boost)));
        assert!(!state.submit_setting(0, DacSetting::Filter(DigitalFilter::Nos)));
        assert_eq!(
            state.settings_snapshot().requested,
            Some(DacSetting::Gain(GainLevel::High))
        );
    }

    #[test]
    fn completing_output_mode_only_updates_last_output() {
        let mut state = State::new();
        ready(&mut state);
        let boost = DacSetting::OutputMode(OutputMode::Boost);
        assert!(state.submit_setting(0, boost));
        assert_eq!(state.settings.pending.take(), Some(boost));
        assert!(state.complete(0, Work::WriteSetting(boost), Ok(Completed::Setting(boost)),));
        let snapshot = state.settings_snapshot();
        assert_eq!(
            snapshot.last_sent.get(SettingKind::OutputMode),
            Some(DacSetting::OutputMode(OutputMode::Boost))
        );
        assert_eq!(snapshot.last_sent.get(SettingKind::Gain), None);
        assert_eq!(snapshot.last_sent.get(SettingKind::Filter), None);
        assert_eq!(snapshot.requested, None);
        assert!(snapshot.can_set());
    }

    #[test]
    fn filter_write_error_sets_filter_kind_and_invalidate_clears_all_last_sent() {
        let mut state = State::new();
        ready(&mut state);
        for setting in [
            DacSetting::Gain(GainLevel::Mid),
            DacSetting::OutputMode(OutputMode::Normal),
            DacSetting::Filter(DigitalFilter::Fast),
        ] {
            assert!(state.submit_setting(0, setting));
            assert_eq!(state.settings.pending.take(), Some(setting));
            assert!(state.complete(
                0,
                Work::WriteSetting(setting),
                Ok(Completed::Setting(setting)),
            ));
        }
        let before_error = state.settings_snapshot();
        assert_eq!(
            before_error.last_sent.get(SettingKind::Gain),
            Some(DacSetting::Gain(GainLevel::Mid))
        );
        assert_eq!(
            before_error.last_sent.get(SettingKind::OutputMode),
            Some(DacSetting::OutputMode(OutputMode::Normal))
        );
        assert_eq!(
            before_error.last_sent.get(SettingKind::Filter),
            Some(DacSetting::Filter(DigitalFilter::Fast))
        );

        let filter = DacSetting::Filter(DigitalFilter::Nos);
        assert!(state.submit_setting(0, filter));
        assert_eq!(state.settings.pending.take(), Some(filter));
        assert!(state.complete(
            0,
            Work::WriteSetting(filter),
            Err(Error::SettingWriteUnknown {
                setting: filter,
                command: 0x11,
                address: 0x60,
                previous_reply: None,
                source: Box::new(Error::Timeout),
            }),
        ));
        let failed = state.settings_snapshot();
        assert_eq!(failed.last_sent.get(SettingKind::Gain), None);
        assert_eq!(failed.last_sent.get(SettingKind::OutputMode), None);
        assert_eq!(failed.last_sent.get(SettingKind::Filter), None);
        let (kind, detail) = failed.error.unwrap();
        assert_eq!(kind, SettingKind::Filter);
        assert!(detail.contains("Digital filter outcome unknown"));

        // Explicit invalidate also clears any last_* while retaining the error.
        ready(&mut state);
        let epoch = state.settings_snapshot().epoch;
        state.invalidate(Status::Reading);
        let after = state.settings_snapshot();
        assert_eq!(after.epoch, epoch + 1);
        assert_eq!(after.last_sent.get(SettingKind::Gain), None);
        assert_eq!(after.last_sent.get(SettingKind::OutputMode), None);
        assert_eq!(after.last_sent.get(SettingKind::Filter), None);
        assert_eq!(after.error, Some((SettingKind::Filter, detail)));
    }

    #[test]
    fn late_setting_result_after_epoch_change_is_ignored() {
        let mut state = State::new();
        ready(&mut state);
        let boost = DacSetting::OutputMode(OutputMode::Boost);
        assert!(state.submit_setting(0, boost));
        assert_eq!(state.settings.pending.take(), Some(boost));
        state.invalidate(Status::Reading);
        ready(&mut state);

        assert!(!state.complete(0, Work::WriteSetting(boost), Ok(Completed::Setting(boost)),));
        assert!(!state.complete(0, Work::WriteSetting(boost), Err(Error::Timeout)));
        let snapshot = state.settings_snapshot();
        assert_eq!(snapshot.epoch, 1);
        assert_eq!(snapshot.last_sent.get(SettingKind::OutputMode), None);
        assert_eq!(snapshot.requested, None);
        assert!(snapshot.error.is_none());
        assert!(snapshot.can_set());
    }

    #[test]
    fn only_the_latest_target_survives_while_a_write_is_in_flight() {
        let mut state = State::new();
        ready(&mut state);
        assert!(state.submit(0, 29));
        assert_eq!(state.pending.take(), Some(29));
        assert!(state.submit(0, 30));
        assert!(state.submit(0, 31));
        ready(&mut state);
        assert_eq!(state.snapshot.requested, Some(31));
        assert_eq!(state.pending.take(), Some(31));
        ready(&mut state);
        assert_eq!(state.snapshot.requested, None);
    }

    #[test]
    fn neither_disconnect_nor_resync_can_replay_a_pending_or_late_target() {
        for status in [Status::Reading, Status::Sync] {
            let mut state = State::new();
            ready(&mut state);
            assert!(state.submit(0, 29));
            state.invalidate(status);
            assert_eq!(state.pending, None);
            assert!(!state.submit(1, 30));
            ready(&mut state);
            assert!(!state.submit(0, 30));
            assert!(state.submit(1, 30));
        }
    }

    #[test]
    fn partial_pair_and_edges_stay_visible_without_accepting_writes() {
        for (reg_10, reg_11) in [(0x50, 0x5c), (0, 1), (0, 0), (255, 255)] {
            let mut state = State::new();
            ready(&mut state);
            assert!(state.submit(0, 29));
            let reading = VolumeReading { reg_10, reg_11 };
            state.confirm(reading);
            assert_eq!(state.snapshot.status, Status::Read(reading));
            assert_eq!(state.pending, None);
            assert!(!state.submit(state.snapshot.epoch, 28));
        }
    }

    #[test]
    fn nudge_target_clamps_range_and_rejects_unadjustable_readings() {
        let mid = VolumeReading {
            reg_10: 0x5c,
            reg_11: 0x5c,
        };
        assert_eq!(mid.step(), 28);
        assert_eq!(nudge_target(mid, 1, None), Some((29, Balance::CENTER)));
        assert_eq!(nudge_target(mid, -1, None), Some((27, Balance::CENTER)));
        assert_eq!(nudge_target(mid, 5, None), Some((33, Balance::CENTER)));

        let low = VolumeReading {
            reg_10: 150,
            reg_11: 150,
        };
        assert_eq!(low.step(), 2);
        assert_eq!(
            nudge_target(low, -5, None),
            Some((MIN_TARGET, Balance::CENTER))
        );

        let high = VolumeReading {
            reg_10: 2,
            reg_11: 2,
        };
        assert_eq!(high.step(), 98);
        assert_eq!(
            nudge_target(high, 5, None),
            Some((MAX_TARGET, Balance::CENTER))
        );

        let at_max = VolumeReading {
            reg_10: 1,
            reg_11: 1,
        };
        assert_eq!(at_max.step(), MAX_TARGET);
        assert_eq!(
            nudge_target(at_max, 1, None),
            Some((MAX_TARGET, Balance::CENTER))
        );

        let l3 = Balance::new(-3).unwrap();
        let skewed = VolumeReading::for_levels(28, l3);
        assert_eq!(nudge_target(skewed, 1, None), Some((29, l3)));
        let clipped = VolumeReading::for_levels(99, l3);
        assert_eq!(nudge_target(clipped, -1, Some(l3)), Some((98, l3)));
        assert_eq!(nudge_target(clipped, -1, None), None);

        let uninferrable = VolumeReading {
            reg_10: 0x50,
            reg_11: 0x5c,
        };
        assert_eq!(nudge_target(uninferrable, 1, None), None);

        for out_of_range in [
            VolumeReading {
                reg_10: 0,
                reg_11: 0,
            },
            VolumeReading {
                reg_10: 255,
                reg_11: 255,
            },
        ] {
            assert_eq!(nudge_target(out_of_range, 1, Some(Balance::CENTER)), None);
        }
    }

    #[test]
    fn nudge_rejects_inactive_or_zero_and_accepts_unadjustable_read() {
        let mut state = State::new();
        // Initial status is Reading.
        assert!(!state.nudge(0, 1));

        for status in [Status::Offline, Status::Reading, Status::Sync] {
            state.invalidate(status);
            let epoch = state.snapshot.epoch;
            assert!(!state.nudge(epoch, 1));
        }

        ready(&mut state);
        let epoch = state.snapshot.epoch;
        assert!(!state.nudge(epoch + 1, 1));
        assert!(!state.nudge(epoch, 0));

        state.stop = true;
        assert!(!state.nudge(epoch, 1));
        state.stop = false;

        // Accepted when Status::Read even if the cached snapshot is not adjustable.
        state.confirm(VolumeReading {
            reg_10: 0x50,
            reg_11: 0x5c,
        });
        let locked_epoch = state.snapshot.epoch;
        assert!(!state.snapshot.adjustable());
        assert!(state.nudge(locked_epoch, 1));
        assert_eq!(state.pending_nudge, 1);
    }

    #[test]
    fn nudge_coalesces_deltas_and_clamps_to_full_span() {
        let now = Instant::now();
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);

        assert!(state.nudge(0, 1));
        assert!(state.nudge(0, 1));
        assert!(state.nudge(0, 1));
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Nudge(3, Some(Balance::CENTER)))
        );
        assert_eq!(state.pending_nudge, 0);
        assert_eq!(state.next(&mut epoch, true, now, now), Next::Wait(None));

        assert!(state.nudge(0, 60));
        assert!(state.nudge(0, 60));
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Nudge(98, Some(Balance::CENTER)))
        );

        assert!(state.nudge(0, -60));
        assert!(state.nudge(0, -60));
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Nudge(-98, Some(Balance::CENTER)))
        );
    }

    #[test]
    fn nudge_adjusts_pending_absolute_write_and_clamps() {
        let now = Instant::now();
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);

        assert!(state.submit(0, 40));
        assert!(state.nudge(0, 2));
        assert_eq!(state.pending_nudge, 0);
        assert_eq!(state.snapshot.requested, Some(42));
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Write(42, Balance::CENTER))
        );
        assert_eq!(state.next(&mut epoch, true, now, now), Next::Wait(None));

        assert!(state.submit(0, 99));
        assert!(state.nudge(0, 5));
        assert_eq!(state.snapshot.requested, Some(99));
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Write(99, Balance::CENTER))
        );
    }

    #[test]
    fn absolute_submit_clears_pending_nudge() {
        let now = Instant::now();
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);

        assert!(state.nudge(0, 3));
        assert_eq!(state.pending_nudge, 3);
        assert!(state.submit(0, 50));
        assert_eq!(state.pending_nudge, 0);
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Write(50, Balance::CENTER))
        );
        assert_eq!(state.next(&mut epoch, true, now, now), Next::Wait(None));
    }

    #[test]
    fn scheduler_orders_setting_write_nudge_then_read() {
        let now = Instant::now();
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);
        state.visible = true;

        let nos = DacSetting::Filter(DigitalFilter::Nos);
        assert!(state.submit_setting(0, nos));
        assert!(state.submit(0, 29));
        // Queue a nudge directly alongside the absolute write to test scheduler priority.
        state.pending_nudge = 2;

        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::WriteSetting(nos))
        );
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Write(29, Balance::CENTER))
        );
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Nudge(2, Some(Balance::CENTER)))
        );
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Read)
        );
    }

    #[test]
    fn complete_nudge_publishes_confirmed_locked_failed_and_ignores_stale_epoch() {
        let mut state = State::new();
        ready(&mut state);

        // Confirmed when adjustable.
        let reading = VolumeReading {
            reg_10: 0x5c,
            reg_11: 0x5c,
        };
        assert!(state.complete(
            0,
            Work::Nudge(1, Some(Balance::CENTER)),
            Ok(Completed::Volume(reading)),
        ));
        assert_eq!(
            state.view().nudge,
            Some(NudgeFeedback {
                seq: 1,
                outcome: NudgeOutcome::Confirmed(28),
            })
        );

        // Locked when balance cannot be inferred.
        let uninferrable = VolumeReading {
            reg_10: 0x50,
            reg_11: 0x5c,
        };
        assert!(state.complete(
            0,
            Work::Nudge(1, Some(Balance::CENTER)),
            Ok(Completed::Volume(uninferrable)),
        ));
        assert_eq!(
            state.view().nudge,
            Some(NudgeFeedback {
                seq: 2,
                outcome: NudgeOutcome::Locked,
            })
        );

        // Failed increments epoch, clears pending_nudge, and publishes Failed.
        let failed_epoch = state.snapshot.epoch;
        assert!(state.nudge(failed_epoch, 2));
        assert!(state.complete(
            failed_epoch,
            Work::Nudge(1, Some(Balance::CENTER)),
            Err(Error::Timeout),
        ));
        assert_eq!(state.snapshot.epoch, failed_epoch + 1);
        assert_eq!(state.pending_nudge, 0);
        assert_eq!(
            state.view().nudge,
            Some(NudgeFeedback {
                seq: 3,
                outcome: NudgeOutcome::Failed(Error::Timeout.to_string()),
            })
        );

        // Stale epoch result does not change nudge or seq.
        assert!(!state.complete(
            0,
            Work::Nudge(1, Some(Balance::CENTER)),
            Ok(Completed::Volume(reading)),
        ));
        assert!(!state.complete(
            0,
            Work::Nudge(1, Some(Balance::CENTER)),
            Err(Error::Timeout),
        ));
        assert_eq!(state.nudge_seq, 3);
        assert_eq!(
            state.view().nudge,
            Some(NudgeFeedback {
                seq: 3,
                outcome: NudgeOutcome::Failed(Error::Timeout.to_string()),
            })
        );
    }

    #[test]
    fn missing_handle_and_invalidate_clear_pending_nudge_but_preserve_feedback() {
        let now = Instant::now();
        let due = now + RETRY;
        let mut state = State::new();
        let mut epoch = 0;
        ready(&mut state);

        assert!(state.complete(
            0,
            Work::Nudge(1, Some(Balance::CENTER)),
            Ok(Completed::Volume(VolumeReading {
                reg_10: 0x5c,
                reg_11: 0x5c,
            })),
        ));
        let expected = Some(NudgeFeedback {
            seq: 1,
            outcome: NudgeOutcome::Confirmed(28),
        });
        assert_eq!(state.view().nudge, expected);

        assert!(state.nudge(0, 4));
        assert_eq!(
            state.next(&mut epoch, false, now, due),
            Next::Wait(Some(RETRY))
        );
        assert_eq!(state.pending_nudge, 0);
        assert_eq!(state.view().nudge, expected);

        assert!(state.nudge(0, -2));
        state.invalidate(Status::Reading);
        assert_eq!(state.pending_nudge, 0);
        assert_eq!(state.view().nudge, expected);
    }

    #[test]
    fn resolve_balance_handles_inferred_clipped_unsettled_and_partial_readings() {
        let l3 = Balance::new(-3).unwrap();
        let r4 = Balance::new(4).unwrap();

        // Directly inferred.
        assert_eq!(
            resolve_balance(VolumeReading::for_levels(28, l3), None, None),
            BalanceState::Known(l3)
        );
        assert_eq!(
            resolve_balance(VolumeReading::for_levels(28, r4), None, None),
            BalanceState::Known(r4)
        );

        // Clipped at 0 matches hint -> Known; mismatch or no hint -> Unknown.
        let clipped = VolumeReading::for_levels(99, l3);
        assert_eq!(clipped.balance(), None);
        assert_eq!(
            resolve_balance(clipped, Some(l3), None),
            BalanceState::Known(l3)
        );
        assert_eq!(
            resolve_balance(clipped, Some(Balance::CENTER), None),
            BalanceState::Unknown
        );
        assert_eq!(resolve_balance(clipped, None, None), BalanceState::Unknown);

        // Unsettled matches expected -> Known.
        assert_eq!(
            resolve_balance(VolumeReading::for_levels(28, l3), None, Some(l3)),
            BalanceState::Known(l3)
        );

        // Unsettled mismatch (partial write: left at new step 29, right still at old step 28) -> NeedsSync.
        let old = VolumeReading::for_levels(28, l3);
        let new = VolumeReading::for_levels(29, l3);
        let partial = VolumeReading {
            reg_10: new.reg_10,
            reg_11: old.reg_11,
        };
        assert_eq!(
            resolve_balance(partial, Some(l3), Some(l3)),
            BalanceState::NeedsSync
        );
    }

    #[test]
    fn confirm_tracks_balance_state_hint_and_adjustability() {
        let l3 = Balance::new(-3).unwrap();
        let mut state = State::new();

        // L3 at step 28 is adjustable and balance_adjustable.
        state.confirm(VolumeReading::for_levels(28, l3));
        assert_eq!(state.snapshot.balance, BalanceState::Known(l3));
        assert_eq!(state.balance_hint, Some(l3));
        assert_eq!(state.unsettled, None);
        assert!(state.snapshot.adjustable());
        assert!(state.snapshot.balance_adjustable());

        // Unknown reading locks volume (invalidates volume epoch) but keeps balance_adjustable and hint.
        let clipped_other = VolumeReading {
            reg_10: 1,
            reg_11: 0,
        };
        state.confirm(clipped_other);
        assert_eq!(state.snapshot.epoch, 1);
        assert_eq!(state.snapshot.balance, BalanceState::Unknown);
        assert_eq!(state.balance_hint, Some(l3));
        assert!(!state.snapshot.adjustable());
        assert!(state.snapshot.balance_adjustable());

        // NeedsSync locks volume, keeps hint and unsettled, but allows balance_adjustable.
        state.unsettled = Some(l3);
        let partial = VolumeReading {
            reg_10: VolumeReading::for_levels(29, l3).reg_10,
            reg_11: VolumeReading::for_levels(28, l3).reg_11,
        };
        state.confirm(partial);
        assert_eq!(state.snapshot.balance, BalanceState::NeedsSync);
        assert_eq!(state.balance_hint, Some(l3));
        assert_eq!(state.unsettled, Some(l3));
        assert!(!state.snapshot.adjustable());
        assert!(state.snapshot.balance_adjustable());

        // Matching read clears unsettled and restores Known(l3).
        state.confirm(VolumeReading::for_levels(29, l3));
        assert_eq!(state.snapshot.balance, BalanceState::Known(l3));
        assert_eq!(state.unsettled, None);
        assert!(state.snapshot.adjustable());
    }

    #[test]
    fn scheduler_carries_known_balance_orders_set_balance_and_drops_when_unknown_or_no_handle() {
        let now = Instant::now();
        let due = now + RETRY;
        let l3 = Balance::new(-3).unwrap();
        let r2 = Balance::new(2).unwrap();

        let mut state = State::new();
        let mut epoch = 0;
        state.confirm(VolumeReading::for_levels(28, l3));
        let nos = DacSetting::Filter(DigitalFilter::Nos);
        assert!(state.submit_setting(0, nos));
        assert!(state.submit(0, 30));
        assert!(state.submit_balance(0, r2));

        // Priority: WriteSetting -> SetBalance -> Write(step, balance).
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::WriteSetting(nos))
        );
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::SetBalance(r2))
        );
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Write(30, l3))
        );

        // Pending volume write is dropped when snapshot.balance is not Known, continuing to next work.
        state.pending = Some(31);
        state.snapshot.requested = Some(31);
        state.snapshot.balance = BalanceState::Unknown;
        state.pending_nudge = 1;
        assert_eq!(
            state.next(&mut epoch, true, now, now),
            Next::Run(Work::Nudge(1, Some(l3)))
        );
        assert_eq!(state.pending, None);
        assert_eq!(state.snapshot.requested, None);

        // Without a handle, pending_balance and requested_balance are cleared.
        state.snapshot.requested_balance = None;
        assert!(state.submit_balance(0, Balance::CENTER));
        assert_eq!(
            state.next(&mut epoch, false, now, due),
            Next::Wait(Some(RETRY))
        );
        assert_eq!(state.pending_balance, None);
        assert_eq!(state.snapshot.requested_balance, None);
    }

    #[test]
    fn submit_balance_validates_state_and_allows_needs_sync_recovery() {
        let l3 = Balance::new(-3).unwrap();
        let mut state = State::new();

        // Rejected while Reading.
        assert!(!state.submit_balance(0, Balance::CENTER));

        // Rejected at out-of-range step (0 or 100).
        for edge in [
            VolumeReading {
                reg_10: 0,
                reg_11: 0,
            },
            VolumeReading {
                reg_10: 255,
                reg_11: 255,
            },
        ] {
            state.confirm(edge);
            let epoch = state.snapshot.epoch;
            assert!(!state.snapshot.balance_adjustable());
            assert!(!state.submit_balance(epoch, Balance::CENTER));
        }

        // Accepted when NeedsSync at valid step.
        state.unsettled = Some(l3);
        let partial = VolumeReading {
            reg_10: VolumeReading::for_levels(29, l3).reg_10,
            reg_11: VolumeReading::for_levels(28, l3).reg_11,
        };
        state.confirm(partial);
        let epoch = state.snapshot.epoch;
        assert_eq!(state.snapshot.balance, BalanceState::NeedsSync);
        assert!(!state.snapshot.adjustable());
        assert!(state.snapshot.balance_adjustable());

        // Rejected on wrong epoch or when stopped.
        assert!(!state.submit_balance(epoch + 1, Balance::CENTER));
        state.stop = true;
        assert!(!state.submit_balance(epoch, Balance::CENTER));
        state.stop = false;

        // Accepted once, then rejected while requested_balance is in flight.
        assert!(state.submit_balance(epoch, Balance::CENTER));
        assert_eq!(state.pending_balance, Some(Balance::CENTER));
        assert_eq!(state.snapshot.requested_balance, Some(Balance::CENTER));
        assert!(!state.snapshot.balance_adjustable());
        assert!(!state.submit_balance(epoch, l3));
    }

    #[test]
    fn complete_tracks_unsettled_on_write_errors_and_clears_on_set_balance() {
        let l3 = Balance::new(-3).unwrap();
        let mut state = State::new();
        state.confirm(VolumeReading::for_levels(28, l3));

        // Pre-write errors do not set unsettled.
        for pre_write_err in [
            Error::ReadBeforeWrite(Box::new(Error::Timeout)),
            Error::StateChanged(VolumeReading::for_levels(28, l3)),
            Error::BalanceUnknown(VolumeReading {
                reg_10: 0x50,
                reg_11: 0x5c,
            }),
            Error::UnverifiedEdge,
            Error::AtMinimum,
        ] {
            let epoch = state.snapshot.epoch;
            assert!(state.complete(epoch, Work::Write(29, l3), Err(pre_write_err)));
            assert_eq!(state.unsettled, None);
            assert_eq!(state.snapshot.status, Status::Sync);
            state.confirm(VolumeReading::for_levels(28, l3));
        }

        // VolumeWriteUnknown sets unsettled = Some(L3) and Status::Sync.
        let epoch = state.snapshot.epoch;
        assert!(state.complete(
            epoch,
            Work::Write(29, l3),
            Err(Error::VolumeWriteUnknown {
                command: 0x10,
                source: Box::new(Error::Timeout),
            }),
        ));
        assert_eq!(state.unsettled, Some(l3));
        assert_eq!(state.snapshot.status, Status::Sync);

        // Subsequent partial readback resolves to NeedsSync.
        let partial = VolumeReading {
            reg_10: VolumeReading::for_levels(29, l3).reg_10,
            reg_11: VolumeReading::for_levels(28, l3).reg_11,
        };
        let sync_epoch = state.snapshot.epoch;
        assert!(state.complete(sync_epoch, Work::Open, Ok(Completed::Volume(partial))));
        assert_eq!(state.snapshot.balance, BalanceState::NeedsSync);
        assert_eq!(state.unsettled, Some(l3));

        // Nudge without write does not clear unsettled.
        assert!(state.complete(
            sync_epoch,
            Work::Nudge(1, Some(l3)),
            Ok(Completed::Volume(partial)),
        ));
        assert_eq!(state.unsettled, Some(l3));
        assert_eq!(state.snapshot.balance, BalanceState::NeedsSync);
        assert_eq!(
            state.view().nudge.map(|f| f.outcome),
            Some(NudgeOutcome::Locked)
        );

        // SetBalance(Center) succeeds -> Known(Center), unsettled = None, requested_balance = None.
        assert!(state.submit_balance(sync_epoch, Balance::CENTER));
        assert_eq!(state.pending_balance.take(), Some(Balance::CENTER));
        let centered = VolumeReading::for_levels(29, Balance::CENTER);
        assert!(state.complete(
            sync_epoch,
            Work::SetBalance(Balance::CENTER),
            Ok(Completed::VolumeWritten(centered, Balance::CENTER)),
        ));
        assert_eq!(state.snapshot.balance, BalanceState::Known(Balance::CENTER));
        assert_eq!(state.balance_hint, Some(Balance::CENTER));
        assert_eq!(state.unsettled, None);
        assert_eq!(state.snapshot.requested_balance, None);
        assert!(state.snapshot.adjustable());

        // Nudge write failure falls back to hint (or expected balance on UnexpectedReadBack).
        let nudge_epoch = state.snapshot.epoch;
        assert!(state.complete(
            nudge_epoch,
            Work::Nudge(1, Some(l3)),
            Err(Error::VolumeWriteUnknown {
                command: 0x10,
                source: Box::new(Error::Timeout),
            }),
        ));
        assert_eq!(state.unsettled, Some(l3));

        // Nudge write success updates balance_hint and clears unsettled.
        let r2 = Balance::new(2).unwrap();
        let next_epoch = state.snapshot.epoch;
        let written = VolumeReading::for_levels(29, r2);
        assert!(state.complete(
            next_epoch,
            Work::Nudge(1, Some(l3)),
            Ok(Completed::VolumeWritten(written, r2)),
        ));
        assert_eq!(state.snapshot.balance, BalanceState::Known(r2));
        assert_eq!(state.balance_hint, Some(r2));
        assert_eq!(state.unsettled, None);
        assert_eq!(
            state.view().nudge.map(|f| f.outcome),
            Some(NudgeOutcome::Confirmed(29))
        );
    }
}

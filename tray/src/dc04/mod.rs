mod hid;
mod protocol;

use hidapi::{HidApi, HidDevice, HidError};
use std::{cell::Cell, error::Error as StdError, fmt, str::FromStr, time::Duration};

pub use hid::collections;

pub fn is_button_event(input: &[u8]) -> bool {
    protocol::is_button_event(input)
}

pub struct Device {
    handle: HidDevice,
    trace: bool,
    button_seen: Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GainLevel {
    Low,
    Mid,
    High,
}

impl fmt::Display for GainLevel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Low => "low",
            Self::Mid => "mid",
            Self::High => "high",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputMode {
    Normal,
    Boost,
}

impl fmt::Display for OutputMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Normal => "normal",
            Self::Boost => "boost",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigitalFilter {
    Fast,
    Slow,
    LowLatencyFast,
    LowLatencySlow,
    Nos,
}

impl fmt::Display for DigitalFilter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Fast => "fast",
            Self::Slow => "slow",
            Self::LowLatencyFast => "ld-fast",
            Self::LowLatencySlow => "ld-slow",
            Self::Nos => "nos",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EcoMode {
    Off,
    On,
}

impl fmt::Display for EcoMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Off => "off",
            Self::On => "on",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Gain,
    OutputMode,
    Filter,
    EcoMode,
}

impl SettingKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Gain => "Gain",
            Self::OutputMode => "Output mode",
            Self::Filter => "Digital filter",
            Self::EcoMode => "Eco mode",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DacSetting {
    Gain(GainLevel),
    OutputMode(OutputMode),
    Filter(DigitalFilter),
    EcoMode(EcoMode),
}

impl DacSetting {
    pub fn kind(self) -> SettingKind {
        match self {
            Self::Gain(_) => SettingKind::Gain,
            Self::OutputMode(_) => SettingKind::OutputMode,
            Self::Filter(_) => SettingKind::Filter,
            Self::EcoMode(_) => SettingKind::EcoMode,
        }
    }

    pub fn name(self) -> &'static str {
        self.kind().name()
    }

    pub fn value(self) -> String {
        match self {
            Self::Gain(level) => level.to_string(),
            Self::OutputMode(mode) => mode.to_string(),
            Self::Filter(filter) => filter.to_string(),
            Self::EcoMode(mode) => mode.to_string(),
        }
    }
}

/// Channel balance in iBasso web units. Negative: left louder (web "L1".."L10").
/// Positive: right louder ("R1".."R10"). Zero: centered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Balance(i8);

impl Balance {
    pub const CENTER: Self = Self(0);
    pub const MAX_OFFSET: i8 = 10;

    pub fn new(offset: i8) -> Option<Self> {
        (-Self::MAX_OFFSET..=Self::MAX_OFFSET)
            .contains(&offset)
            .then_some(Self(offset))
    }

    pub fn offset(self) -> i8 {
        self.0
    }
}

impl fmt::Display for Balance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 {
            formatter.write_str("Center")
        } else if self.0 < 0 {
            write!(formatter, "L{}", self.0.unsigned_abs())
        } else {
            write!(formatter, "R{}", self.0)
        }
    }
}

impl FromStr for Balance {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("c") || value.eq_ignore_ascii_case("center") || value == "0" {
            return Ok(Self::CENTER);
        }
        let (sign, rest) = match value.as_bytes().first() {
            Some(b'l' | b'L') => (-1i8, &value[1..]),
            Some(b'r' | b'R') => (1i8, &value[1..]),
            _ => return Err(()),
        };
        if rest.is_empty() || rest.starts_with('0') || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return Err(());
        }
        let amount = rest.parse::<i8>().map_err(|_| ())?;
        if (1..=Self::MAX_OFFSET).contains(&amount) {
            Ok(Self(sign * amount))
        } else {
            Err(())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeReading {
    pub reg_10: u8,
    pub reg_11: u8,
}

impl VolumeReading {
    pub fn for_levels(step: u8, balance: Balance) -> Self {
        let [reg_10, reg_11] = protocol::channel_codes(step, balance);
        Self { reg_10, reg_11 }
    }

    pub fn step(self) -> u8 {
        // Balance reduces the code on one channel and leaves the base code on the other.
        protocol::volume_step(self.reg_10.max(self.reg_11))
    }

    pub fn balance(self) -> Option<Balance> {
        let high = self.reg_10.max(self.reg_11);
        let low = self.reg_10.min(self.reg_11);
        let diff = high - low;
        if high == 0 || diff > Balance::MAX_OFFSET as u8 {
            return None;
        }
        if low == 0 && high != Balance::MAX_OFFSET as u8 {
            return None;
        }
        if diff == 0 {
            return Some(Balance::CENTER);
        }
        let offset = diff as i8;
        if self.reg_10 < self.reg_11 {
            Balance::new(-offset)
        } else {
            Balance::new(offset)
        }
    }

    pub fn balance_with_hint(self, hint: Option<Balance>) -> Option<Balance> {
        self.balance().or_else(|| {
            let hint = hint?;
            (Self::for_levels(self.step(), hint) == self).then_some(hint)
        })
    }

    pub fn centered(self) -> bool {
        self.reg_10 == self.reg_11 && self.reg_10 != 0
    }

    pub fn adjustable(self) -> bool {
        self.centered() && (MIN_TARGET..=MAX_TARGET).contains(&self.step())
    }
}

// Until the edge transitions have been verified on hardware.
pub const MIN_TARGET: u8 = 1;
pub const MAX_TARGET: u8 = 99;

impl fmt::Display for VolumeReading {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "step={} balance=", self.step())?;
        match self.balance() {
            Some(balance) => write!(formatter, "{balance}")?,
            None => formatter.write_str("unknown")?,
        }
        write!(
            formatter,
            " reg_0x10=0x{:02X} reg_0x11=0x{:02X}",
            self.reg_10, self.reg_11
        )
    }
}

pub enum VolumeDownEvent {
    Planned {
        before: VolumeReading,
        target: VolumeReading,
    },
    LeftStoreReply,
}

#[derive(Clone, Copy)]
enum Target {
    Down,
    BenchEdge(u8),
}

impl Device {
    pub fn open(api: &HidApi) -> Result<Self, Error> {
        let mut matches = collections(api).filter(|info| hid::is_control_collection(info));
        let info = matches.next().ok_or(Error::NoDevice)?;

        if matches.next().is_some() {
            return Err(Error::MultipleDevices);
        }

        Ok(Self {
            handle: info.open_device(api).map_err(|source| Error::Hid {
                operation: "opening the DC04 Pro HID collection",
                source,
            })?,
            trace: false,
            button_seen: Cell::new(false),
        })
    }

    /// Log HID output, write lengths, and matching input to stderr for diagnostics.
    pub fn with_hid_trace(mut self, trace: bool) -> Self {
        self.trace = trace;
        self
    }

    /// Return whether a hardware button event was observed during an earlier HID
    /// exchange and clear the flag.
    pub fn take_button_event(&self) -> bool {
        self.button_seen.replace(false)
    }

    /// Wait passively for input reports without writing to the DAC. Reads once with
    /// `timeout` and then drains queued reports with zero timeout (up to 64 reports).
    pub fn wait_button_event(&self, timeout: Duration) -> Result<bool, Error> {
        drain_button_events(
            |wait, buffer| hid::read_input(&self.handle, wait, buffer),
            timeout,
            &self.button_seen,
            self.trace,
        )
    }

    /// Read a single raw input report without sending any output report.
    pub fn watch_input(&self, timeout: Duration, buffer: &mut [u8]) -> Result<usize, Error> {
        hid::read_input(&self.handle, timeout, buffer)
    }

    /// Read the FPGA version over the same HID collection used by the iBasso web app.
    pub fn fpga_version(&self) -> Result<u8, Error> {
        hid::query(
            &self.handle,
            &protocol::FPGA_QUERY,
            protocol::FPGA_COMMAND,
            self.trace,
            &self.button_seen,
        )
    }

    pub fn volume(&self) -> Result<u8, Error> {
        Ok(self.volume_reading()?.step())
    }

    pub fn volume_reading(&self) -> Result<VolumeReading, Error> {
        let [first, second] = protocol::VOLUME_REGISTERS;
        Ok(VolumeReading {
            reg_10: self.volume_register(first)?,
            reg_11: self.volume_register(second)?,
        })
    }

    /// Lower the volume by one step at centered balance and verify both registers.
    /// Consumes the handle so another attempt opens a new session and reads again.
    pub fn volume_down(
        self,
        progress: impl FnMut(VolumeDownEvent),
    ) -> Result<VolumeReading, Error> {
        change_volume(
            || self.volume_reading(),
            |report| {
                hid::write_report(
                    &self.handle,
                    report,
                    "sending a volume output report",
                    self.trace,
                    &self.button_seen,
                )
            },
            Target::Down,
            progress,
            || true,
        )
    }

    /// Check both registers before writing, then verify both codes after writing.
    /// Keeps the current balance inferred from the fresh reading.
    /// The session owner can cancel between output reports.
    pub fn set_volume(
        &self,
        target: u8,
        active: impl Fn() -> bool,
    ) -> Result<VolumeReading, Error> {
        self.write_levels_with(|before| plan_volume_step(before, target), active)
    }

    /// Write an explicit step and balance if `guard` accepts the fresh reading.
    pub fn set_levels(
        &self,
        step: u8,
        balance: Balance,
        guard: impl FnOnce(VolumeReading) -> bool,
        active: impl Fn() -> bool,
    ) -> Result<VolumeReading, Error> {
        self.write_levels_with(
            |before| {
                if guard(before) {
                    Ok((step, balance))
                } else {
                    Err(Error::StateChanged(before))
                }
            },
            active,
        )
    }

    /// Change channel balance at the current step inferred from the fresh reading.
    pub fn set_balance(
        &self,
        balance: Balance,
        active: impl Fn() -> bool,
    ) -> Result<VolumeReading, Error> {
        self.write_levels_with(|before| Ok((before.step(), balance)), active)
    }

    /// Send both DAC setting reports in order. Progress receives the command and DAC
    /// address of each matching reply. Success only confirms those two replies.
    pub fn set_setting(
        &self,
        setting: DacSetting,
        active: impl Fn() -> bool,
        progress: impl FnMut(u8, u8),
    ) -> Result<(), Error> {
        send_setting(
            |report| {
                hid::write_report(
                    &self.handle,
                    report,
                    "sending a DAC setting output report",
                    self.trace,
                    &self.button_seen,
                )
            },
            setting,
            active,
            progress,
        )
    }

    /// Explicit CLI bench operation: 0 and 100 are not exposed by the tray.
    /// Only leave 0 after a fresh FF/FF reading. Never write from 00/00.
    pub fn bench_edge(&self, target: u8) -> Result<VolumeReading, Error> {
        self.change(Target::BenchEdge(target), || true)
    }

    fn write_levels_with(
        &self,
        plan: impl FnOnce(VolumeReading) -> Result<(u8, Balance), Error>,
        active: impl Fn() -> bool,
    ) -> Result<VolumeReading, Error> {
        write_levels(
            || self.volume_reading(),
            |report| {
                hid::write_report(
                    &self.handle,
                    report,
                    "sending a volume output report",
                    self.trace,
                    &self.button_seen,
                )
            },
            plan,
            active,
        )
    }

    fn change(&self, target: Target, active: impl Fn() -> bool) -> Result<VolumeReading, Error> {
        change_volume(
            || self.volume_reading(),
            |report| {
                hid::write_report(
                    &self.handle,
                    report,
                    "sending a volume output report",
                    self.trace,
                    &self.button_seen,
                )
            },
            target,
            |_| {},
            active,
        )
    }

    fn volume_register(&self, register: u8) -> Result<u8, Error> {
        hid::query(
            &self.handle,
            &protocol::volume_query(register),
            protocol::VOLUME_COMMAND,
            self.trace,
            &self.button_seen,
        )
    }
}

const MAX_DRAIN_REPORTS: usize = 64;

fn drain_button_events(
    mut read: impl FnMut(Duration, &mut [u8]) -> Result<usize, Error>,
    timeout: Duration,
    button_seen: &Cell<bool>,
    trace: bool,
) -> Result<bool, Error> {
    let mut saw_button = button_seen.get();
    let mut buffer = [0; 256];
    for index in 0..MAX_DRAIN_REPORTS {
        let wait = if index == 0 { timeout } else { Duration::ZERO };
        let size = read(wait, &mut buffer)?;
        if size == 0 {
            break;
        }
        if protocol::is_button_event(&buffer[..size]) {
            saw_button = true;
            if trace {
                eprintln!(
                    "HID IN button event ({size} bytes): {:02X?}",
                    &buffer[..size]
                );
            }
        } else if trace {
            eprintln!("HID IN ignored ({size} bytes): {:02X?}", &buffer[..size]);
        }
    }
    button_seen.set(false);
    Ok(saw_button)
}

fn send_setting(
    mut write: impl FnMut(&[u8; 17]) -> Result<(), Error>,
    setting: DacSetting,
    active: impl Fn() -> bool,
    mut progress: impl FnMut(u8, u8),
) -> Result<(), Error> {
    let mut previous_reply = None;
    for report in &protocol::setting_writes(setting) {
        let (command, address) = (report[1], report[4]);
        let result = if active() {
            write(report)
        } else {
            Err(Error::SessionEnded)
        };
        result.map_err(|source| Error::SettingWriteUnknown {
            setting,
            command,
            address,
            previous_reply,
            source: Box::new(source),
        })?;
        progress(command, address);
        previous_reply = Some((command, address));
    }
    Ok(())
}

fn plan_volume_step(before: VolumeReading, target: u8) -> Result<(u8, Balance), Error> {
    let balance = before.balance().ok_or(Error::BalanceUnknown(before))?;
    Ok((target, balance))
}

fn write_levels(
    mut read: impl FnMut() -> Result<VolumeReading, Error>,
    mut write: impl FnMut(&[u8; 17]) -> Result<(), Error>,
    plan: impl FnOnce(VolumeReading) -> Result<(u8, Balance), Error>,
    active: impl Fn() -> bool,
) -> Result<VolumeReading, Error> {
    if !active() {
        return Err(Error::SessionEnded);
    }
    let before = read().map_err(|source| Error::ReadBeforeWrite(Box::new(source)))?;
    let (step, balance) = plan(before)?;
    if !(MIN_TARGET..=MAX_TARGET).contains(&before.step())
        || !(MIN_TARGET..=MAX_TARGET).contains(&step)
    {
        return Err(Error::UnverifiedEdge);
    }
    let target = VolumeReading::for_levels(step, balance);
    if before == target {
        return Ok(before);
    }
    for report in &protocol::volume_writes([target.reg_10, target.reg_11]) {
        if !active() {
            return Err(Error::SessionEnded);
        }
        let command = report[1];
        write(report).map_err(|source| Error::VolumeWriteUnknown {
            command,
            source: Box::new(source),
        })?;
    }

    if !active() {
        return Err(Error::SessionEnded);
    }
    let observed = read().map_err(|source| Error::ReadBackUnknown(Box::new(source)))?;
    if observed != target {
        return Err(Error::UnexpectedReadBack {
            expected: target,
            observed,
        });
    }
    Ok(observed)
}

fn change_volume(
    mut read: impl FnMut() -> Result<VolumeReading, Error>,
    mut write: impl FnMut(&[u8; 17]) -> Result<(), Error>,
    requested: Target,
    mut progress: impl FnMut(VolumeDownEvent),
    active: impl Fn() -> bool,
) -> Result<VolumeReading, Error> {
    if !active() {
        return Err(Error::SessionEnded);
    }
    let before = read().map_err(|source| Error::ReadBeforeWrite(Box::new(source)))?;
    let target_step = match requested {
        Target::Down => before.step().checked_sub(1).ok_or(Error::AtMinimum)?,
        Target::BenchEdge(step @ (0 | 100)) if before.adjustable() => step,
        Target::BenchEdge(1) if before.step() == 0 => 1,
        _ => return Err(Error::UnverifiedEdge),
    };
    // Equal, nonzero codes cannot be the result of clipping a nonzero balance
    // offset to zero. Unequal codes could also be left by a partial write.
    if !before.centered() {
        return Err(Error::UnconfirmedCenter(before));
    }
    let code = protocol::volume_code(target_step);
    let target = VolumeReading {
        reg_10: code,
        reg_11: code,
    };
    progress(VolumeDownEvent::Planned { before, target });
    for report in &protocol::volume_writes([code, code]) {
        if !active() {
            return Err(Error::SessionEnded);
        }
        let command = report[1];
        write(report).map_err(|source| Error::VolumeWriteUnknown {
            command,
            source: Box::new(source),
        })?;
        if command == protocol::LEFT_VOLUME_STORE {
            progress(VolumeDownEvent::LeftStoreReply);
        }
    }

    if !active() {
        return Err(Error::SessionEnded);
    }
    let observed = read().map_err(|source| Error::ReadBackUnknown(Box::new(source)))?;
    if observed != target {
        return Err(Error::UnexpectedReadBack {
            expected: target,
            observed,
        });
    }
    Ok(observed)
}

const OUTCOME_UNKNOWN: &str =
    "Volume outcome unknown. Reconnect if needed and run dc04-cli get --raw before another write";

#[derive(Debug)]
pub enum Error {
    NoDevice,
    MultipleDevices,
    Hid {
        operation: &'static str,
        source: HidError,
    },
    Timeout,
    ShortWrite {
        expected: usize,
        written: usize,
    },
    AtMinimum,
    UnverifiedEdge,
    SessionEnded,
    UnconfirmedCenter(VolumeReading),
    BalanceUnknown(VolumeReading),
    StateChanged(VolumeReading),
    ReadBeforeWrite(Box<Error>),
    VolumeWriteUnknown {
        command: u8,
        source: Box<Error>,
    },
    SettingWriteUnknown {
        setting: DacSetting,
        command: u8,
        address: u8,
        previous_reply: Option<(u8, u8)>,
        source: Box<Error>,
    },
    ReadBackUnknown(Box<Error>),
    UnexpectedReadBack {
        expected: VolumeReading,
        observed: VolumeReading,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDevice => {
                formatter.write_str("No DC04 Pro control collection (262a:187f, 000c:0001) found")
            }
            Self::MultipleDevices => {
                formatter.write_str("Multiple DC04 Pro control collections found. Connect one DAC.")
            }
            Self::Hid { operation, source } => {
                write!(formatter, "HID error while {operation}: {source}")
            }
            Self::Timeout => {
                formatter.write_str("Timed out waiting for the matching DC04 Pro input report")
            }
            Self::ShortWrite { expected, written } => write!(
                formatter,
                "Incomplete DC04 Pro output report: wrote {written} of {expected} bytes"
            ),
            Self::AtMinimum => formatter.write_str("Already at step 0; no volume write sent."),
            Self::UnverifiedEdge => formatter.write_str(
                "Transition involving step 0 or 100 is not enabled; no volume write sent.",
            ),
            Self::SessionEnded => formatter.write_str("The active DAC session ended."),
            Self::UnconfirmedCenter(reading) => write!(
                formatter,
                "Cannot confirm centered balance ({reading}); no volume write sent. Center the balance and read again at a low, nonzero step."
            ),
            Self::BalanceUnknown(reading) => write!(
                formatter,
                "Cannot determine channel balance ({reading}); no volume write sent. Choose a balance first."
            ),
            Self::StateChanged(reading) => write!(
                formatter,
                "DAC state changed before writing ({reading}); no volume write sent."
            ),
            Self::ReadBeforeWrite(source) => write!(
                formatter,
                "Current DAC state unknown; no volume write attempted: {source}"
            ),
            Self::VolumeWriteUnknown { command, source } => write!(
                formatter,
                "{OUTCOME_UNKNOWN}. Volume command 0x{command:02X}: {source}"
            ),
            Self::SettingWriteUnknown {
                setting,
                command,
                address,
                previous_reply,
                source,
            } => {
                let name = setting.name();
                write!(
                    formatter,
                    "{name} outcome unknown. {name} command 0x{command:02X} (DAC 0x{address:02X}) failed: {source}. "
                )?;
                if let Some((command, address)) = previous_reply {
                    write!(
                        formatter,
                        "First report (command 0x{command:02X}, DAC 0x{address:02X}) received a matching reply."
                    )
                } else {
                    formatter.write_str("Second report was skipped.")
                }
            }
            Self::ReadBackUnknown(source) => {
                write!(
                    formatter,
                    "{OUTCOME_UNKNOWN}. Cannot read back both registers: {source}"
                )
            }
            Self::UnexpectedReadBack { expected, observed } => write!(
                formatter,
                "{OUTCOME_UNKNOWN}. Expected {expected}; read back {observed}."
            ),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Hid { source, .. } => Some(source),
            Self::ReadBeforeWrite(source)
            | Self::VolumeWriteUnknown { source, .. }
            | Self::SettingWriteUnknown { source, .. }
            | Self::ReadBackUnknown(source) => Some(source.as_ref()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: VolumeReading = VolumeReading {
        reg_10: 0x5c,
        reg_11: 0x5c,
    };
    const TARGET: VolumeReading = VolumeReading {
        reg_10: 0x5d,
        reg_11: 0x5d,
    };

    #[test]
    fn gain_timeout_on_first_report_skips_second_report() {
        let mut sent = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                Err(Error::Timeout)
            },
            DacSetting::Gain(GainLevel::Low),
            || true,
            |_, _| panic!("unexpected reply"),
        )
        .unwrap_err();

        assert_eq!(sent, [0x15]);
        let message = error.to_string();
        assert!(message.starts_with("Gain outcome unknown. Gain command"));
        assert!(message.contains("0x15 (DAC 0x60) failed: Timed out"));
        assert!(message.contains("Second report was skipped"));
    }

    #[test]
    fn gain_timeout_on_second_report_preserves_first_reply() {
        let mut sent = Vec::new();
        let mut replies = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                match report[1] {
                    0x15 => Ok(()),
                    0x16 => Err(Error::Timeout),
                    _ => panic!("unexpected gain command"),
                }
            },
            DacSetting::Gain(GainLevel::Mid),
            || true,
            |command, address| replies.push((command, address)),
        )
        .unwrap_err();

        assert_eq!(sent, [0x15, 0x16]);
        assert_eq!(replies, [(0x15, 0x60)]);
        let message = error.to_string();
        assert!(message.starts_with("Gain outcome unknown. Gain command"));
        assert!(message.contains("0x16 (DAC 0x62) failed: Timed out"));
        assert!(
            message.contains("First report (command 0x15, DAC 0x60) received a matching reply")
        );
    }

    #[test]
    fn gain_succeeds_after_both_replies() {
        let mut sent = Vec::new();
        let mut replies = Vec::new();
        send_setting(
            |report| {
                sent.push(report[1]);
                Ok(())
            },
            DacSetting::Gain(GainLevel::High),
            || true,
            |command, address| replies.push((command, address)),
        )
        .unwrap();

        assert_eq!(sent, [0x15, 0x16]);
        assert_eq!(replies, [(0x15, 0x60), (0x16, 0x62)]);
    }

    #[test]
    fn gain_stops_if_session_ends_after_first_reply() {
        let active = std::cell::Cell::new(true);
        let mut sent = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                Ok(())
            },
            DacSetting::Gain(GainLevel::High),
            || active.get(),
            |_, _| active.set(false),
        )
        .unwrap_err();

        assert_eq!(sent, [0x15]);
        assert!(matches!(
            error,
            Error::SettingWriteUnknown {
                setting: DacSetting::Gain(GainLevel::High),
                previous_reply: Some((0x15, 0x60)),
                source,
                ..
            } if matches!(*source, Error::SessionEnded)
        ));
    }

    #[test]
    fn output_mode_timeout_on_second_report_preserves_first_reply() {
        let mut sent = Vec::new();
        let mut replies = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                match report[1] {
                    0x17 => Ok(()),
                    0x18 => Err(Error::Timeout),
                    _ => panic!("unexpected output mode command"),
                }
            },
            DacSetting::OutputMode(OutputMode::Boost),
            || true,
            |command, address| replies.push((command, address)),
        )
        .unwrap_err();

        assert_eq!(sent, [0x17, 0x18]);
        assert_eq!(replies, [(0x17, 0x60)]);
        let message = error.to_string();
        assert!(message.starts_with("Output mode outcome unknown"));
        assert!(message.contains("0x18 (DAC 0x62) failed: Timed out"));
        assert!(
            message.contains("First report (command 0x17, DAC 0x60) received a matching reply")
        );
        assert!(matches!(
            error,
            Error::SettingWriteUnknown {
                setting: DacSetting::OutputMode(OutputMode::Boost),
                command: 0x18,
                address: 0x62,
                previous_reply: Some((0x17, 0x60)),
                source,
            } if matches!(*source, Error::Timeout)
        ));
    }

    #[test]
    fn filter_stops_if_session_ends_after_first_reply() {
        let active = std::cell::Cell::new(true);
        let mut sent = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                Ok(())
            },
            DacSetting::Filter(DigitalFilter::Slow),
            || active.get(),
            |_, _| active.set(false),
        )
        .unwrap_err();

        assert_eq!(sent, [0x11]);
        let message = error.to_string();
        assert!(message.starts_with("Digital filter outcome unknown"));
        assert!(
            message.contains("First report (command 0x11, DAC 0x60) received a matching reply")
        );
        assert!(matches!(
            error,
            Error::SettingWriteUnknown {
                setting: DacSetting::Filter(DigitalFilter::Slow),
                command: 0x12,
                address: 0x62,
                previous_reply: Some((0x11, 0x60)),
                source,
            } if matches!(*source, Error::SessionEnded)
        ));
    }

    #[test]
    fn eco_mode_succeeds_after_both_replies() {
        let mut sent = Vec::new();
        let mut replies = Vec::new();
        send_setting(
            |report| {
                sent.push(report[1]);
                Ok(())
            },
            DacSetting::EcoMode(EcoMode::On),
            || true,
            |command, address| replies.push((command, address)),
        )
        .unwrap();

        assert_eq!(sent, [0x19, 0x20]);
        assert_eq!(replies, [(0x19, 0x2c), (0x20, 0xa2)]);
    }

    #[test]
    fn eco_mode_timeout_on_first_report_skips_second_report() {
        let mut sent = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                Err(Error::Timeout)
            },
            DacSetting::EcoMode(EcoMode::On),
            || true,
            |_, _| panic!("unexpected reply"),
        )
        .unwrap_err();

        assert_eq!(sent, [0x19]);
        let message = error.to_string();
        assert!(message.starts_with("Eco mode outcome unknown"));
        assert!(message.contains("Second report was skipped."));
        assert!(matches!(
            error,
            Error::SettingWriteUnknown {
                setting: DacSetting::EcoMode(EcoMode::On),
                command: 0x19,
                address: 0x2c,
                previous_reply: None,
                source,
            } if matches!(*source, Error::Timeout)
        ));
    }

    #[test]
    fn eco_mode_timeout_on_second_report_preserves_first_reply() {
        let mut sent = Vec::new();
        let mut replies = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                match report[1] {
                    0x19 => Ok(()),
                    0x20 => Err(Error::Timeout),
                    _ => panic!("unexpected eco mode command"),
                }
            },
            DacSetting::EcoMode(EcoMode::On),
            || true,
            |command, address| replies.push((command, address)),
        )
        .unwrap_err();

        assert_eq!(sent, [0x19, 0x20]);
        assert_eq!(replies, [(0x19, 0x2c)]);
        let message = error.to_string();
        assert!(message.starts_with("Eco mode outcome unknown"));
        assert!(
            message.contains("First report (command 0x19, DAC 0x2C) received a matching reply")
        );
        assert!(matches!(
            error,
            Error::SettingWriteUnknown {
                setting: DacSetting::EcoMode(EcoMode::On),
                command: 0x20,
                address: 0xa2,
                previous_reply: Some((0x19, 0x2c)),
                source,
            } if matches!(*source, Error::Timeout)
        ));
    }

    #[test]
    fn eco_mode_stops_if_session_ends_after_first_reply() {
        let active = std::cell::Cell::new(true);
        let mut sent = Vec::new();
        let error = send_setting(
            |report| {
                sent.push(report[1]);
                Ok(())
            },
            DacSetting::EcoMode(EcoMode::Off),
            || active.get(),
            |_, _| active.set(false),
        )
        .unwrap_err();

        assert_eq!(sent, [0x19]);
        assert!(matches!(
            error,
            Error::SettingWriteUnknown {
                setting: DacSetting::EcoMode(EcoMode::Off),
                command: 0x20,
                address: 0xa2,
                previous_reply: Some((0x19, 0x2c)),
                source,
            } if matches!(*source, Error::SessionEnded)
        ));
    }

    fn lower_one(
        read: impl FnMut() -> Result<VolumeReading, Error>,
        write: impl FnMut(&[u8; 17]) -> Result<(), Error>,
        progress: impl FnMut(VolumeDownEvent),
    ) -> Result<VolumeReading, Error> {
        change_volume(read, write, Target::Down, progress, || true)
    }

    #[test]
    fn lowers_one_step_with_vendor_reports_and_fresh_readback() {
        let mut reads = [BEFORE, TARGET].into_iter();
        let mut sent = Vec::new();
        let result = lower_one(
            || Ok(reads.next().unwrap()),
            |report| {
                sent.push(*report);
                Ok(())
            },
            |_| {},
        )
        .unwrap();

        assert_eq!((BEFORE.step(), result.step()), (28, 27));
        assert!(reads.next().is_none());
        assert_eq!(
            sent.iter().map(|report| report[1]).collect::<Vec<_>>(),
            [0x01, 0x02, 0x09, 0x0a, 0x13, 0x03, 0x04, 0x0b, 0x0c, 0x14]
        );
        assert_eq!(
            sent[0],
            [
                0, 0x01, 0x11, 0x88, 0x60, 0, 0, 5, 9, 0, 1, 0, 0x5d, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            sent[4],
            [
                0, 0x13, 0x11, 0xa0, 0xa2, 0, 0x10, 1, 0x5d, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            sent[9],
            [
                0, 0x14, 0x11, 0xa0, 0xa2, 0, 0x11, 1, 0x5d, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn sends_no_volume_report_at_minimum_or_with_uncertain_balance() {
        let minimum = VolumeReading {
            reg_10: 0xff,
            reg_11: 0xff,
        };
        let result = lower_one(|| Ok(minimum), |_| panic!("unexpected write"), |_| {});
        assert!(matches!(result, Err(Error::AtMinimum)));
        for reading in [
            VolumeReading {
                reg_11: 0x5b,
                ..BEFORE
            },
            VolumeReading {
                reg_10: 0,
                reg_11: 0,
            },
        ] {
            let result = lower_one(|| Ok(reading), |_| panic!("unexpected write"), |_| {});
            assert!(matches!(result, Err(Error::UnconfirmedCenter(_))));
        }
    }

    #[test]
    fn timeout_after_left_store_stops_without_retry_or_readback() {
        let mut reads = [BEFORE].into_iter();
        let mut sent = Vec::new();
        let result = lower_one(
            || Ok(reads.next().unwrap()),
            |report| {
                sent.push(report[1]);
                if report[1] == 0x03 {
                    Err(Error::Timeout)
                } else {
                    Ok(())
                }
            },
            |_| {},
        );
        assert!(matches!(
            result,
            Err(Error::VolumeWriteUnknown { command: 0x03, .. })
        ));
        assert_eq!(sent, [0x01, 0x02, 0x09, 0x0a, 0x13, 0x03]);
    }

    #[test]
    fn refuses_to_confirm_when_only_one_register_matches() {
        let partial = VolumeReading {
            reg_11: BEFORE.reg_11,
            ..TARGET
        };
        let mut reads = [BEFORE, partial].into_iter();
        let result = lower_one(|| Ok(reads.next().unwrap()), |_| Ok(()), |_| {});
        assert!(
            matches!(result, Err(Error::UnexpectedReadBack { expected: TARGET, observed }) if observed == partial)
        );
    }

    #[test]
    fn arbitrary_increase_writes_and_verifies_the_requested_code() {
        let target = VolumeReading {
            reg_10: 0x54,
            reg_11: 0x54,
        };
        let mut reads = [BEFORE, target].into_iter();
        let mut stored = Vec::new();
        let verified = write_levels(
            || Ok(reads.next().unwrap()),
            |report| {
                if matches!(report[1], 0x13 | 0x14) {
                    stored.push((report[6], report[8]));
                }
                Ok(())
            },
            |before| plan_volume_step(before, 33),
            || true,
        )
        .unwrap();
        assert_eq!(verified, target);
        assert_eq!(stored, [(0x10, 0x54), (0x11, 0x54)]);
    }

    #[test]
    fn endpoints_cannot_be_selected_normally_and_zero_code_cannot_enable_writes() {
        let minimum = VolumeReading {
            reg_10: 255,
            reg_11: 255,
        };
        let maximum = VolumeReading {
            reg_10: 0,
            reg_11: 0,
        };
        for (reading, step) in [(BEFORE, 0), (BEFORE, 100), (minimum, 1), (maximum, 99)] {
            assert!(
                write_levels(
                    || Ok(reading),
                    |_| panic!("unexpected write"),
                    |before| plan_volume_step(before, step),
                    || true,
                )
                .is_err()
            );
        }
        assert!(
            change_volume(
                || Ok(maximum),
                |_| panic!("unexpected write"),
                Target::BenchEdge(1),
                |_| {},
                || true,
            )
            .is_err()
        );
    }

    #[test]
    fn session_invalidation_between_reports_stops_at_the_last_in_flight_report() {
        let active = std::cell::Cell::new(true);
        let mut reads = [BEFORE].into_iter();
        let mut sent = Vec::new();
        let result = write_levels(
            || Ok(reads.next().unwrap()),
            |report| {
                sent.push(report[1]);
                if report[1] == protocol::LEFT_VOLUME_STORE {
                    active.set(false);
                }
                Ok(())
            },
            |before| plan_volume_step(before, 27),
            || active.get(),
        );
        assert!(matches!(result, Err(Error::SessionEnded)));
        assert_eq!(sent, [0x01, 0x02, 0x09, 0x0a, 0x13]);
    }

    #[test]
    fn parses_and_displays_balance_values() {
        assert_eq!(Balance::default(), Balance::CENTER);
        assert_eq!(Balance::CENTER.offset(), 0);
        assert_eq!(Balance::CENTER.to_string(), "Center");
        assert_eq!(Balance::new(-3).unwrap().to_string(), "L3");
        assert_eq!(Balance::new(10).unwrap().to_string(), "R10");
        assert_eq!(Balance::new(-11), None);
        assert_eq!(Balance::new(11), None);

        for text in ["c", "C", "center", "Center", "CENTER", "0"] {
            assert_eq!(text.parse::<Balance>(), Ok(Balance::CENTER), "{text}");
        }
        for offset in 1..=Balance::MAX_OFFSET {
            assert_eq!(
                format!("L{offset}").parse(),
                Ok(Balance::new(-offset).unwrap())
            );
            assert_eq!(
                format!("l{offset}").parse(),
                Ok(Balance::new(-offset).unwrap())
            );
            assert_eq!(
                format!("R{offset}").parse(),
                Ok(Balance::new(offset).unwrap())
            );
            assert_eq!(
                format!("r{offset}").parse(),
                Ok(Balance::new(offset).unwrap())
            );
        }
        for invalid in [
            "", "L0", "R0", "L11", "R11", "-1", "-10", "1", "+1", "L-1", "R+1", "L01", "R05", "X3",
        ] {
            assert!(invalid.parse::<Balance>().is_err(), "{invalid}");
        }

        assert_eq!(
            VolumeReading {
                reg_10: 0x59,
                reg_11: 0x5c,
            }
            .to_string(),
            "step=28 balance=L3 reg_0x10=0x59 reg_0x11=0x5C"
        );
        assert_eq!(
            VolumeReading {
                reg_10: 5,
                reg_11: 0,
            }
            .to_string(),
            "step=95 balance=unknown reg_0x10=0x05 reg_0x11=0x00"
        );
    }

    #[test]
    fn infers_balance_from_register_pairs_or_returns_none_when_ambiguous() {
        let b = |offset| Balance::new(offset).unwrap();
        assert_eq!(BEFORE.balance(), Some(Balance::CENTER));
        assert_eq!(
            VolumeReading {
                reg_10: 154,
                reg_11: 154,
            }
            .balance(),
            Some(Balance::CENTER)
        );
        assert_eq!(
            VolumeReading {
                reg_10: 0x59,
                reg_11: 0x5c,
            }
            .balance(),
            Some(b(-3))
        );
        assert_eq!(
            VolumeReading {
                reg_10: 0x5c,
                reg_11: 0x59,
            }
            .balance(),
            Some(b(3))
        );
        assert_eq!(
            VolumeReading {
                reg_10: 10,
                reg_11: 0,
            }
            .balance(),
            Some(b(10))
        );
        assert_eq!(
            VolumeReading {
                reg_10: 0,
                reg_11: 10,
            }
            .balance(),
            Some(b(-10))
        );

        for ambiguous in [
            VolumeReading {
                reg_10: 0,
                reg_11: 0,
            },
            VolumeReading {
                reg_10: 0x5c,
                reg_11: 0x51,
            },
            VolumeReading {
                reg_10: 0x51,
                reg_11: 0x5c,
            },
            VolumeReading {
                reg_10: 5,
                reg_11: 0,
            },
            VolumeReading {
                reg_10: 0,
                reg_11: 9,
            },
            VolumeReading {
                reg_10: 11,
                reg_11: 0,
            },
        ] {
            assert_eq!(ambiguous.balance(), None, "{ambiguous:?}");
        }
    }

    #[test]
    fn resolves_clipped_balance_with_matching_hint_and_ignores_hint_when_unique() {
        let b = |offset| Balance::new(offset).unwrap();
        let clipped = VolumeReading {
            reg_10: 5,
            reg_11: 0,
        };
        assert_eq!(clipped.balance(), None);
        assert_eq!(clipped.balance_with_hint(Some(b(10))), Some(b(10)));
        assert_eq!(clipped.balance_with_hint(Some(b(5))), Some(b(5)));
        assert_eq!(clipped.balance_with_hint(Some(b(4))), None);
        assert_eq!(clipped.balance_with_hint(Some(b(-10))), None);
        assert_eq!(clipped.balance_with_hint(None), None);

        let unique = VolumeReading {
            reg_10: 0x59,
            reg_11: 0x5c,
        };
        assert_eq!(unique.balance_with_hint(Some(b(4))), Some(b(-3)));
    }

    #[test]
    fn round_trips_step_and_balance_across_unclipped_range() {
        for step in 1..=89 {
            for offset in -Balance::MAX_OFFSET..=Balance::MAX_OFFSET {
                let balance = Balance::new(offset).unwrap();
                let reading = VolumeReading::for_levels(step, balance);
                assert_eq!(reading.step(), step, "step={step} offset={offset}");
                assert_eq!(
                    reading.balance(),
                    Some(balance),
                    "step={step} offset={offset}"
                );
            }
        }
    }

    #[test]
    fn write_levels_sends_balanced_channel_reports_and_verifies_readback() {
        let r3 = Balance::new(3).unwrap();
        let target = VolumeReading::for_levels(28, r3);
        assert_eq!(
            target,
            VolumeReading {
                reg_10: 0x5c,
                reg_11: 0x59,
            }
        );

        let mut reads = [BEFORE, target].into_iter();
        let mut sent = Vec::new();
        let observed = write_levels(
            || Ok(reads.next().unwrap()),
            |report| {
                sent.push(*report);
                Ok(())
            },
            |_| Ok((28, r3)),
            || true,
        )
        .unwrap();

        assert_eq!(observed, target);
        assert_eq!(sent.len(), 10);
        assert_eq!(
            sent[0],
            [
                0, 0x01, 0x11, 0x88, 0x60, 0, 0, 5, 9, 0, 1, 0, 0x5c, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            sent[9],
            [
                0, 0x14, 0x11, 0xa0, 0xa2, 0, 0x11, 1, 0x59, 0, 0, 0, 0, 0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn write_levels_skips_writes_on_noop_or_plan_error_and_handles_mid_write_failures() {
        let r3 = Balance::new(3).unwrap();
        let target = VolumeReading::for_levels(28, r3);

        // No-op when before == target.
        let noop = write_levels(
            || Ok(target),
            |_| panic!("unexpected write"),
            |_| Ok((28, r3)),
            || true,
        )
        .unwrap();
        assert_eq!(noop, target);

        // Plan error sends no reports.
        let plan_err = write_levels(
            || Ok(BEFORE),
            |_| panic!("unexpected write"),
            |before| Err(Error::StateChanged(before)),
            || true,
        );
        assert!(matches!(plan_err, Err(Error::StateChanged(r)) if r == BEFORE));

        // Failure at 0x13 stops before right-channel reports.
        let mut sent = Vec::new();
        let write_err = write_levels(
            || Ok(BEFORE),
            |report| {
                sent.push(report[1]);
                if report[1] == protocol::LEFT_VOLUME_STORE {
                    Err(Error::Timeout)
                } else {
                    Ok(())
                }
            },
            |_| Ok((28, r3)),
            || true,
        );
        assert!(matches!(
            write_err,
            Err(Error::VolumeWriteUnknown { command: 0x13, .. })
        ));
        assert_eq!(sent, [0x01, 0x02, 0x09, 0x0a, 0x13]);

        // Session ending after 0x13 stops before report 0x03.
        let active = std::cell::Cell::new(true);
        let mut sent = Vec::new();
        let session_err = write_levels(
            || Ok(BEFORE),
            |report| {
                sent.push(report[1]);
                if report[1] == protocol::LEFT_VOLUME_STORE {
                    active.set(false);
                }
                Ok(())
            },
            |_| Ok((28, r3)),
            || active.get(),
        );
        assert!(matches!(session_err, Err(Error::SessionEnded)));
        assert_eq!(sent, [0x01, 0x02, 0x09, 0x0a, 0x13]);

        // Readback mismatch reports UnexpectedReadBack.
        let mismatched = VolumeReading {
            reg_10: 0x5c,
            reg_11: 0x5c,
        };
        let mut reads = [BEFORE, mismatched].into_iter();
        let readback_err = write_levels(
            || Ok(reads.next().unwrap()),
            |_| Ok(()),
            |_| Ok((28, r3)),
            || true,
        );
        assert!(matches!(
            readback_err,
            Err(Error::UnexpectedReadBack { expected, observed })
                if expected == target && observed == mismatched
        ));
    }

    #[test]
    fn set_volume_preserves_inferred_balance_and_rejects_unknown_balance() {
        let l3 = Balance::new(-3).unwrap();
        let before = VolumeReading::for_levels(28, l3);
        let expected = VolumeReading::for_levels(33, l3);
        let mut reads = [before, expected].into_iter();
        let mut stored = Vec::new();

        let verified = write_levels(
            || Ok(reads.next().unwrap()),
            |report| {
                if matches!(report[1], 0x13 | 0x14) {
                    stored.push((report[6], report[8]));
                }
                Ok(())
            },
            |reading| plan_volume_step(reading, 33),
            || true,
        )
        .unwrap();

        assert_eq!(verified, expected);
        assert_eq!(stored, [(0x10, expected.reg_10), (0x11, expected.reg_11)]);

        for unknown in [
            VolumeReading {
                reg_10: 5,
                reg_11: 0,
            },
            VolumeReading {
                reg_10: 0,
                reg_11: 0,
            },
            VolumeReading {
                reg_10: 0x5c,
                reg_11: 0x50,
            },
        ] {
            let err = write_levels(
                || Ok(unknown),
                |_| panic!("unexpected write"),
                |reading| plan_volume_step(reading, 30),
                || true,
            )
            .unwrap_err();
            assert!(matches!(err, Error::BalanceUnknown(r) if r == unknown));
        }
    }

    fn button_report() -> [u8; 32] {
        let mut report = [0; 32];
        report[4..6].copy_from_slice(&[0xfe, 0x01]);
        report
    }

    fn other_report() -> [u8; 32] {
        let mut report = [0; 32];
        report[6..10].copy_from_slice(&[0x41, 0x01, 0x5c, 0x5c]);
        report
    }

    #[test]
    fn device_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Device>();
    }

    #[test]
    fn drain_returns_false_after_single_read_when_no_report_arrives() {
        let initial_timeout = Duration::from_millis(120);
        let button_seen = Cell::new(false);
        let mut timeouts = Vec::new();

        let result = drain_button_events(
            |timeout, _buffer| {
                timeouts.push(timeout);
                Ok(0)
            },
            initial_timeout,
            &button_seen,
            false,
        )
        .unwrap();

        assert!(!result);
        assert_eq!(timeouts, [initial_timeout]);
    }

    #[test]
    fn drain_uses_zero_timeout_after_first_read_and_detects_button_event() {
        let initial_timeout = Duration::from_millis(120);
        let button_seen = Cell::new(false);
        let mut reports = [other_report(), button_report()].into_iter();
        let mut timeouts = Vec::new();

        let result = drain_button_events(
            |timeout, buffer| {
                timeouts.push(timeout);
                match reports.next() {
                    Some(report) => {
                        buffer[..report.len()].copy_from_slice(&report);
                        Ok(report.len())
                    }
                    None => Ok(0),
                }
            },
            initial_timeout,
            &button_seen,
            false,
        )
        .unwrap();

        assert!(result);
        assert_eq!(timeouts, [initial_timeout, Duration::ZERO, Duration::ZERO]);
    }

    #[test]
    fn drain_returns_false_when_only_non_button_reports_arrive() {
        let button_seen = Cell::new(false);
        let mut reports = [other_report(), other_report()].into_iter();

        let result = drain_button_events(
            |_timeout, buffer| match reports.next() {
                Some(report) => {
                    buffer[..report.len()].copy_from_slice(&report);
                    Ok(report.len())
                }
                None => Ok(0),
            },
            Duration::from_millis(50),
            &button_seen,
            false,
        )
        .unwrap();

        assert!(!result);
    }

    #[test]
    fn drain_returns_true_and_clears_preexisting_button_seen_flag() {
        let button_seen = Cell::new(true);

        let result = drain_button_events(
            |_timeout, _buffer| Ok(0),
            Duration::from_millis(50),
            &button_seen,
            false,
        )
        .unwrap();

        assert!(result);
        assert!(!button_seen.get());
    }

    #[test]
    fn drain_propagates_error_from_subsequent_read() {
        let button_seen = Cell::new(false);
        let mut call = 0;

        let error = drain_button_events(
            |_timeout, buffer| {
                call += 1;
                if call == 1 {
                    let report = button_report();
                    buffer[..report.len()].copy_from_slice(&report);
                    Ok(report.len())
                } else {
                    Err(Error::Timeout)
                }
            },
            Duration::from_millis(50),
            &button_seen,
            false,
        )
        .unwrap_err();

        assert!(matches!(error, Error::Timeout));
        assert_eq!(call, 2);
    }

    #[test]
    fn drain_caps_continuous_reports_at_64_reads() {
        let button_seen = Cell::new(false);
        let mut calls = 0;

        let result = drain_button_events(
            |_timeout, buffer| {
                calls += 1;
                let report = other_report();
                buffer[..report.len()].copy_from_slice(&report);
                Ok(report.len())
            },
            Duration::from_millis(50),
            &button_seen,
            false,
        )
        .unwrap();

        assert!(!result);
        assert_eq!(calls, 64);
    }
}

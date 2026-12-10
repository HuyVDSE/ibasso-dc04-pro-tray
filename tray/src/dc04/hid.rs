use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use super::{Error, protocol};

const VID: u16 = 0x262a;
const PID: u16 = 0x187f;
const USAGE_PAGE: u16 = 0x000c;
const USAGE: u16 = 0x0001;
const RESPONSE_TIMEOUT: Duration = Duration::from_millis(500);

pub fn collections(api: &HidApi) -> impl Iterator<Item = &DeviceInfo> {
    api.device_list()
        .filter(|info| info.vendor_id() == VID && info.product_id() == PID)
}

pub(super) fn is_control_collection(info: &DeviceInfo) -> bool {
    info.usage_page() == USAGE_PAGE && info.usage() == USAGE
}

pub(super) fn read_input(
    handle: &HidDevice,
    timeout: Duration,
    buffer: &mut [u8],
) -> Result<usize, Error> {
    let timeout_ms = if timeout.is_zero() {
        0
    } else {
        timeout.as_millis().clamp(1, i32::MAX as u128) as i32
    };
    handle
        .read_timeout(buffer, timeout_ms)
        .map_err(|source| Error::Hid {
            operation: "reading the input report",
            source,
        })
}

pub(super) fn query(
    handle: &HidDevice,
    output: &[u8],
    command: u8,
    trace: bool,
    button_seen: &Cell<bool>,
) -> Result<u8, Error> {
    exchange(
        handle,
        output,
        "sending a query output report",
        trace,
        button_seen,
        |input| protocol::response_byte(input, command),
    )
}

pub(super) fn write_report(
    handle: &HidDevice,
    output: &[u8; 17],
    operation: &'static str,
    trace: bool,
    button_seen: &Cell<bool>,
) -> Result<(), Error> {
    exchange(handle, output, operation, trace, button_seen, |input| {
        protocol::matching_response(input, output[1]).map(|_| ())
    })
}

fn exchange<T>(
    handle: &HidDevice,
    output: &[u8],
    write_operation: &'static str,
    trace: bool,
    button_seen: &Cell<bool>,
    parse: impl Fn(&[u8]) -> Option<T>,
) -> Result<T, Error> {
    if trace {
        eprintln!("HID OUT ({} bytes): {output:02X?}", output.len());
    }
    let written = handle.write(output).map_err(|source| Error::Hid {
        operation: write_operation,
        source,
    })?;
    if trace {
        eprintln!("HID write returned {written} bytes");
    }
    if written < output.len() {
        return Err(Error::ShortWrite {
            expected: output.len(),
            written,
        });
    }

    read_matching_response(
        |timeout, buffer| read_input(handle, timeout, buffer),
        trace,
        button_seen,
        parse,
    )
}

fn read_matching_response<T>(
    mut read: impl FnMut(Duration, &mut [u8]) -> Result<usize, Error>,
    trace: bool,
    button_seen: &Cell<bool>,
    parse: impl Fn(&[u8]) -> Option<T>,
) -> Result<T, Error> {
    let deadline = Instant::now() + RESPONSE_TIMEOUT;
    let mut input = [0; 256];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(Error::Timeout);
        }
        let size = read(remaining.max(Duration::from_millis(1)), &mut input)?;
        if size == 0 {
            return Err(Error::Timeout);
        }
        if protocol::is_button_event(&input[..size]) {
            button_seen.set(true);
            if trace {
                eprintln!(
                    "HID IN button event ({size} bytes): {:02X?}",
                    &input[..size]
                );
            }
            continue;
        }
        if let Some(value) = parse(&input[..size]) {
            if trace {
                eprintln!("HID IN matched ({size} bytes): {:02X?}", &input[..size]);
            }
            return Ok(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button_report() -> [u8; 32] {
        let mut report = [0; 32];
        report[4..6].copy_from_slice(&[0xfe, 0x01]);
        report
    }

    fn volume_reply(code: u8) -> [u8; 32] {
        let mut report = [0; 32];
        report[6..9].copy_from_slice(&[protocol::VOLUME_COMMAND, 0x01, code]);
        report
    }

    #[test]
    fn records_button_event_received_while_waiting_for_matching_reply() {
        let mut reports = [button_report(), volume_reply(0x5c)].into_iter();
        let button_seen = Cell::new(false);

        let value = read_matching_response(
            |_timeout, buffer| match reports.next() {
                Some(report) => {
                    buffer[..report.len()].copy_from_slice(&report);
                    Ok(report.len())
                }
                None => Ok(0),
            },
            false,
            &button_seen,
            |input| protocol::response_byte(input, protocol::VOLUME_COMMAND),
        )
        .unwrap();

        assert_eq!(value, 0x5c);
        assert!(button_seen.get());
    }

    #[test]
    fn preserves_button_event_flag_when_matching_reply_times_out() {
        let mut reports = [button_report()].into_iter();
        let button_seen = Cell::new(false);

        let error = read_matching_response(
            |_timeout, buffer| match reports.next() {
                Some(report) => {
                    buffer[..report.len()].copy_from_slice(&report);
                    Ok(report.len())
                }
                None => Ok(0),
            },
            false,
            &button_seen,
            |input| protocol::response_byte(input, protocol::VOLUME_COMMAND),
        )
        .unwrap_err();

        assert!(matches!(error, Error::Timeout));
        assert!(button_seen.get());
    }

    #[test]
    fn leaves_button_flag_clear_when_ignoring_non_button_reports() {
        let mut other = [0; 32];
        other[6] = protocol::FPGA_COMMAND;
        let mut reports = [other, volume_reply(0x4c)].into_iter();
        let button_seen = Cell::new(false);

        let value = read_matching_response(
            |_timeout, buffer| match reports.next() {
                Some(report) => {
                    buffer[..report.len()].copy_from_slice(&report);
                    Ok(report.len())
                }
                None => Ok(0),
            },
            false,
            &button_seen,
            |input| protocol::response_byte(input, protocol::VOLUME_COMMAND),
        )
        .unwrap();

        assert_eq!(value, 0x4c);
        assert!(!button_seen.get());
    }
}

use hidapi::HidApi;
use ibasso_dc04_pro::dc04::{
    self, Balance, DacSetting, Device, DigitalFilter, EcoMode, GainLevel, OutputMode,
    VolumeDownEvent,
};
use std::{
    env,
    error::Error,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

const USAGE: &str = "Usage: dc04-cli <list | get [--raw] | fpga | volume-down [--unplug-test] | volume-set <1..99> [--balance <c|L1..L10|R1..R10>] | set-balance <c|L1..L10|R1..R10> | set-gain <low|mid|high> | set-output <normal|boost> | set-filter <fast|slow|ld-fast|ld-slow|nos> | set-eco <off|on> | bench-edge <0|1|100> | watch [--seconds <1..600>] [--read] | --version>\nPrefix get, fpga, volume-set, set-balance, set-gain, set-output, set-filter, or set-eco with --trace to log HID reports to stderr.\nbench-edge is for hardware tests only. Stop playback and unplug headphones first.";

enum Command {
    List,
    Get { raw: bool },
    Fpga,
    VolumeDown { unplug_test: bool },
    VolumeSet { step: u8, balance: Option<Balance> },
    SetBalance(Balance),
    SetSetting(DacSetting),
    BenchEdge(u8),
    Watch { seconds: u64, read: bool },
}

fn run(command: Command, trace: bool) -> Result<(), Box<dyn Error>> {
    let api = HidApi::new()?;
    match command {
        Command::List => {
            let mut collections = dc04::collections(&api).peekable();
            if collections.peek().is_none() {
                println!("No iBasso DC04 Pro HID collections found.");
            }
            for info in collections {
                println!(
                    "{} VID={:04x} PID={:04x} usage_page={:04x} usage={:04x} interface={} path={}",
                    info.product_string().unwrap_or("iBasso DC04 Pro"),
                    info.vendor_id(),
                    info.product_id(),
                    info.usage_page(),
                    info.usage(),
                    info.interface_number(),
                    info.path().to_string_lossy(),
                );
            }
        }
        Command::Get { raw } => {
            let reading = Device::open(&api)?.with_hid_trace(trace).volume_reading()?;
            if raw {
                println!("{reading}");
            } else {
                println!("{}", reading.step());
            }
        }
        Command::Fpga => println!(
            "FPGA version byte: 0x{:02X}",
            Device::open(&api)?.with_hid_trace(trace).fpga_version()?
        ),
        Command::VolumeSet { step, balance } => {
            let device = Device::open(&api)?.with_hid_trace(trace);
            let reading = match balance {
                Some(balance) => device.set_levels(step, balance, |_| true, || true)?,
                None => device.set_volume(step, || true)?,
            };
            println!("Verified: {reading}");
        }
        Command::SetBalance(balance) => {
            println!(
                "Verified: {}",
                Device::open(&api)?
                    .with_hid_trace(trace)
                    .set_balance(balance, || true)?
            );
        }
        Command::SetSetting(setting) => {
            let name = setting.name().to_ascii_lowercase();
            Device::open(&api)?.with_hid_trace(trace).set_setting(
                setting,
                || true,
                |command, address| {
                    eprintln!(
                        "Received matching reply for {name} command 0x{command:02X} (DAC 0x{address:02X})."
                    );
                },
            )?;
            match setting {
                DacSetting::Gain(level) => println!("Sent gain level: {level}"),
                _ => println!("Sent {name}: {}", setting.value()),
            }
        }
        Command::BenchEdge(step) => {
            println!("Verified: {}", Device::open(&api)?.bench_edge(step)?);
        }
        Command::Watch { seconds, read } => {
            let device = Device::open(&api)?;
            let note = if read {
                "Volume is read after button events."
            } else {
                "No reports are sent."
            };
            eprintln!(
                "Watching DC04 Pro input reports for {seconds} s. Press the volume buttons on the DAC now. {note}"
            );
            let start = Instant::now();
            let deadline = start + Duration::from_secs(seconds);
            let max_poll = Duration::from_millis(250);
            let read_debounce = Duration::from_millis(150);
            let mut buffer = [0u8; 256];
            let mut total = 0usize;
            let mut buttons = 0usize;
            let mut pending_read_at: Option<Instant> = None;

            loop {
                let now = Instant::now();
                if let Some(read_at) = pending_read_at
                    && now >= read_at
                {
                    pending_read_at = None;
                    let reading = device.volume_reading()?;
                    println!("Volume after button: {} ({reading})", reading.step());
                }

                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }

                let mut wait = remaining.min(max_poll);
                if let Some(read_at) = pending_read_at {
                    wait = wait.min(read_at.saturating_duration_since(Instant::now()));
                    if wait.is_zero() {
                        continue;
                    }
                }

                let size = device.watch_input(wait, &mut buffer)?;
                if size > 0 {
                    total += 1;
                    let report = &buffer[..size];
                    let is_button = dc04::is_button_event(report);
                    let label = if is_button { "button" } else { "other" };
                    if is_button {
                        buttons += 1;
                        if read {
                            pending_read_at = Some(Instant::now() + read_debounce);
                        }
                    }
                    println!(
                        "+{} ms ({size} bytes) {label}: {report:02X?}",
                        start.elapsed().as_millis()
                    );
                }
            }

            println!("Reports: {total}, button events: {buttons}");
            if buttons == 0 {
                println!("No button events were received.");
            }
        }
        Command::VolumeDown { unplug_test } => {
            let mut resumed_at = None;
            let result = Device::open(&api)?.volume_down(|event| match event {
                VolumeDownEvent::Planned { before, target } => {
                    eprintln!("Before: {before}");
                    eprintln!("Target: {target}");
                }
                VolumeDownEvent::LeftStoreReply if unplug_test => {
                    eprintln!(
                        "Received reply for 0x13 (register 0x10). Unplug the DAC now; keep it unplugged until the CLI exits. Resuming in 5 seconds."
                    );
                    thread::sleep(Duration::from_secs(5));
                    resumed_at = Some(Instant::now());
                }
                VolumeDownEvent::LeftStoreReply => {}
            });
            if let Some(resumed_at) = resumed_at {
                eprintln!(
                    "Time from resuming I/O to result: {} ms",
                    resumed_at.elapsed().as_millis()
                );
            }
            println!("Verified: {}", result?);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let mut args = raw_args.iter().map(String::as_str).peekable();
    let trace = args.next_if(|&arg| arg == "--trace").is_some();
    let rest: Vec<&str> = args.collect();
    let command = match rest.as_slice() {
        ["-V" | "--version"] if !trace => {
            println!(concat!("dc04-cli ", env!("CARGO_PKG_VERSION")));
            return ExitCode::SUCCESS;
        }
        ["-h" | "--help"] if !trace => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        ["list"] => Command::List,
        ["get"] => Command::Get { raw: false },
        ["get", "--raw"] => Command::Get { raw: true },
        ["fpga"] => Command::Fpga,
        ["volume-down"] => Command::VolumeDown { unplug_test: false },
        ["volume-down", "--unplug-test"] => Command::VolumeDown { unplug_test: true },
        ["volume-set", step] => match step.parse::<u8>() {
            Ok(step) if (dc04::MIN_TARGET..=dc04::MAX_TARGET).contains(&step) => {
                Command::VolumeSet {
                    step,
                    balance: None,
                }
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        ["volume-set", step, "--balance", balance] => {
            match (step.parse::<u8>(), balance.parse::<Balance>()) {
                (Ok(step), Ok(balance))
                    if (dc04::MIN_TARGET..=dc04::MAX_TARGET).contains(&step) =>
                {
                    Command::VolumeSet {
                        step,
                        balance: Some(balance),
                    }
                }
                _ => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            }
        }
        ["set-balance", balance] => match balance.parse::<Balance>() {
            Ok(balance) => Command::SetBalance(balance),
            Err(()) => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        ["bench-edge", step @ ("0" | "1" | "100")] => Command::BenchEdge(step.parse().unwrap()),
        ["set-gain", "low"] => Command::SetSetting(DacSetting::Gain(GainLevel::Low)),
        ["set-gain", "mid"] => Command::SetSetting(DacSetting::Gain(GainLevel::Mid)),
        ["set-gain", "high"] => Command::SetSetting(DacSetting::Gain(GainLevel::High)),
        ["set-output", "normal"] => Command::SetSetting(DacSetting::OutputMode(OutputMode::Normal)),
        ["set-output", "boost"] => Command::SetSetting(DacSetting::OutputMode(OutputMode::Boost)),
        ["set-filter", "fast"] => Command::SetSetting(DacSetting::Filter(DigitalFilter::Fast)),
        ["set-filter", "slow"] => Command::SetSetting(DacSetting::Filter(DigitalFilter::Slow)),
        ["set-filter", "ld-fast"] => {
            Command::SetSetting(DacSetting::Filter(DigitalFilter::LowLatencyFast))
        }
        ["set-filter", "ld-slow"] => {
            Command::SetSetting(DacSetting::Filter(DigitalFilter::LowLatencySlow))
        }
        ["set-filter", "nos"] => Command::SetSetting(DacSetting::Filter(DigitalFilter::Nos)),
        ["set-eco", "off"] => Command::SetSetting(DacSetting::EcoMode(EcoMode::Off)),
        ["set-eco", "on"] => Command::SetSetting(DacSetting::EcoMode(EcoMode::On)),
        ["watch", watch_args @ ..] => match parse_watch_args(watch_args) {
            Some((seconds, read)) => Command::Watch { seconds, read },
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if trace
        && !matches!(
            command,
            Command::Get { .. }
                | Command::Fpga
                | Command::VolumeSet { .. }
                | Command::SetBalance(_)
                | Command::SetSetting(_)
        )
    {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match run(command, trace) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_watch_args(args: &[&str]) -> Option<(u64, bool)> {
    let mut seconds = None;
    let mut read = false;
    let mut index = 0;
    while index < args.len() {
        match args[index] {
            "--read" if !read => {
                read = true;
                index += 1;
            }
            "--seconds" if seconds.is_none() => {
                let value = args.get(index + 1)?.parse::<u64>().ok()?;
                if !(1..=600).contains(&value) {
                    return None;
                }
                seconds = Some(value);
                index += 2;
            }
            _ => return None,
        }
    }
    Some((seconds.unwrap_or(30), read))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_watch_arguments_in_any_order_and_rejects_invalid_values() {
        assert_eq!(parse_watch_args(&[]), Some((30, false)));
        assert_eq!(parse_watch_args(&["--read"]), Some((30, true)));
        assert_eq!(parse_watch_args(&["--seconds", "10"]), Some((10, false)));
        assert_eq!(
            parse_watch_args(&["--seconds", "1", "--read"]),
            Some((1, true))
        );
        assert_eq!(
            parse_watch_args(&["--read", "--seconds", "600"]),
            Some((600, true))
        );

        for invalid in [
            &["--seconds"][..],
            &["--seconds", "0"][..],
            &["--seconds", "601"][..],
            &["--seconds", "-1"][..],
            &["--seconds", "abc"][..],
            &["--read", "--read"][..],
            &["--seconds", "5", "--seconds", "10"][..],
            &["--trace"][..],
            &["extra"][..],
        ] {
            assert_eq!(parse_watch_args(invalid), None, "{invalid:?}");
        }
    }
}

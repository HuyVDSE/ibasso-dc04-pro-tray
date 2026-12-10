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

const USAGE: &str = "Usage: dc04-cli <list | get [--raw] | fpga | volume-down [--unplug-test] | volume-set <1..99> [--balance <c|L1..L10|R1..R10>] | set-balance <c|L1..L10|R1..R10> | set-gain <low|mid|high> | set-output <normal|boost> | set-filter <fast|slow|ld-fast|ld-slow|nos> | set-eco <off|on> | bench-edge <0|1|100> | --version>\nPrefix get, fpga, volume-set, set-balance, set-gain, set-output, set-filter, or set-eco with --trace to log HID reports to stderr.\nbench-edge is for hardware tests only. Stop playback and unplug headphones first.";

enum Command {
    List,
    Get { raw: bool },
    Fpga,
    VolumeDown { unplug_test: bool },
    VolumeSet { step: u8, balance: Option<Balance> },
    SetBalance(Balance),
    SetSetting(DacSetting),
    BenchEdge(u8),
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

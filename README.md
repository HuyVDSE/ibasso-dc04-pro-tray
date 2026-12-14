# iBasso DC04 Pro Tray

A portable Windows system tray app for the **iBasso DC04 Pro** USB DAC. It reads and adjusts hardware volume (**1–99**). It also sets channel balance and sends gain, output mode, digital filter, and Eco Mode settings over USB HID.

Tested on **Windows 11 x64** with a **DC04 Pro running FPGA version 1.58**. See the [hardware and portable build test results](research/dc04pro-milestone-4.md).

## Usage

1. Connect the DC04 Pro over USB and run `dc04-tray.exe` without administrator privileges.
2. Left-click the headphones icon in the system tray to view or adjust the volume. If the icon is hidden, click the **^** arrow to show hidden icons.
3. Choose **Low**, **Mid**, or **High** under **Gain Level**, directly below the volume slider. The **DAC Settings** entry in the right-click menu opens the same popup. **Last sent**, next to **Gain Level**, shows the most recent choice that received both HID replies. The app cannot read the current gain from the DAC. See the [gain validation log](research/dc04pro-v0.2.0-gain-validation.md).
4. Choose **Normal** or **Boost** under **Output Mode**, and **Fast**, **Slow**, **LD Fast**, **LD Slow**, or **NOS** under **Digital Filter**. Like gain, these show **Last sent** after both HID replies, because the DAC does not report them back.
5. Press **Ctrl+Alt+Up** or **Ctrl+Alt+Down** anywhere in Windows to change the volume by one step. A small overlay shows the volume the DAC confirmed. The same overlay appears when you press the volume buttons on the DAC while the popup is closed, showing the volume read back from the DAC. Turn the hotkeys on or off with **Volume Hotkeys** in the right-click menu, or pick other keys with **Change Hotkeys…**. The menu notes when another app already uses a key.
6. Use **◀ L**, **Center**, and **R ▶** under **Channel Balance** to shift the balance one step at a time, up to L10 or R10. Unlike the other settings, balance is read back from the DAC, and every volume change keeps it. The tray tooltip shows the current balance. If a balance write is interrupted, the card shows **Sync needed** until you choose a balance again.
7. Choose **Off** or **On** under **Eco Mode**. Like gain, it shows **Last sent** after both HID replies, because the DAC does not report it back.
8. The popup uses the Windows 11 Acrylic backdrop when **Transparency effects** is on, and a solid background when it is off or high contrast is on.
9. Select **Start with Windows** from the menu to launch the app automatically when you sign in.

If you move the executable after enabling startup, run it from its new location and select **Start with Windows (update path)**. If the DAC fails to connect, **DAC Error Details** shows the most recent error.

The app version appears at the top of the tray menu and in **Properties → Details** for `dc04-tray.exe`. Run `dc04-cli --version` to check the CLI version.

## Build from source

Install stable Rust with the `x86_64-pc-windows-msvc` target and **Visual Studio Build Tools** with the C++ toolchain and Windows SDK. Run these commands in PowerShell from the repository root so Cargo picks up the static runtime settings in `.cargo/config.toml`.

```powershell
cargo build --locked --release --target x86_64-pc-windows-msvc --manifest-path tray/Cargo.toml
.\tray\target\x86_64-pc-windows-msvc\release\dc04-tray.exe
```

Run the Rust test suite with:

```powershell
cargo test --locked --target x86_64-pc-windows-msvc --manifest-path tray/Cargo.toml
```

For each release, bump `version` in `tray/Cargo.toml`, run `cargo check --manifest-path tray/Cargo.toml` to refresh `tray/Cargo.lock`, and rebuild. Tag the release commit with the same version, for example `v0.1.1`, so a version reported from the tray can be traced back to its source.

## Check the device with the CLI

The `list` command lists the DAC's HID collections. The `get` command reads the current volume level.

```powershell
.\tray\target\x86_64-pc-windows-msvc\release\dc04-cli.exe list
.\tray\target\x86_64-pc-windows-msvc\release\dc04-cli.exe get
```

## Local web control

The repository includes a script that downloads frontend assets from the iBasso control site for local use with WebHID in Chrome or Edge. From the repository root, use Python 3 and `curl.exe` to populate `local-web/`, then start the server.

```powershell
python .\mirror_ibasso.py
.\Start-Local.ps1
```

Open `http://127.0.0.1:8044/`. See [README-local.md](README-local.md) (Vietnamese) for instructions on granting device access, stopping the server, and understanding its limitations. The downloaded frontend assets belong to their original owners.

## Source and documentation

- [`tray/`](tray/) contains the Windows tray app, CLI, and shared HID code.
- [`docs/system-design.md`](docs/system-design.md) describes the application design.
- [`research/`](research/) contains HID protocol notes and hardware test results.

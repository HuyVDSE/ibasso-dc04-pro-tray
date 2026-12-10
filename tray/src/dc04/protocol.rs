use super::{Balance, DacSetting, DigitalFilter, EcoMode, GainLevel, OutputMode};

pub(super) const FPGA_COMMAND: u8 = 0x58;
pub(super) const VOLUME_COMMAND: u8 = 0x41;
pub(super) const VOLUME_REGISTERS: [u8; 2] = [0x10, 0x11];
pub(super) const LEFT_VOLUME_STORE: u8 = 0x13;

// Index is the iBasso slider position. Value is the DAC's attenuation code.
const VOLUME_TABLE: [u8; 101] = [
    255, 155, 150, 145, 140, 135, 130, 125, 120, 115, 110, 109, 108, 107, 106, 105, 104, 103, 102,
    101, 100, 99, 98, 97, 96, 95, 94, 93, 92, 91, 90, 88, 86, 84, 82, 80, 78, 76, 74, 72, 70, 68,
    66, 64, 62, 60, 58, 56, 54, 52, 50, 49, 48, 47, 46, 45, 44, 43, 42, 41, 40, 39, 38, 37, 36, 35,
    34, 33, 32, 31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16, 15, 14, 13, 12, 11,
    10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0,
];

// HIDAPI takes the report ID (0 for an unnumbered report) followed by the payload.
pub(super) const FPGA_QUERY: [u8; 17] = [
    0,
    FPGA_COMMAND,
    0x12,
    0xdc,
    0x2c,
    4,
    0,
    1,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
];

pub(super) fn volume_query(register: u8) -> [u8; 17] {
    [
        0,
        VOLUME_COMMAND,
        0x12,
        0xe4,
        0xa2,
        0,
        register,
        1,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ]
}

pub(super) fn response_byte(input: &[u8], command: u8) -> Option<u8> {
    let payload = matching_response(input, command)?;
    (payload[7] == 1).then_some(payload[8])
}

pub(super) fn is_button_event(input: &[u8]) -> bool {
    input.len() == 32 && input[4..6] == [0xfe, 0x01]
}

pub(super) fn matching_response(input: &[u8], command: u8) -> Option<&[u8; 32]> {
    // The Windows HIDAPI backend strips the leading zero from unnumbered input.
    let payload: &[u8; 32] = input.try_into().ok()?;
    (!is_button_event(payload) && payload[6] == command).then_some(payload)
}

pub(super) fn volume_step(attenuation: u8) -> u8 {
    // Match the Android controller's rounding when the code falls between two entries.
    VOLUME_TABLE.partition_point(|&code| code > attenuation) as u8
}

pub(super) fn volume_code(step: u8) -> u8 {
    VOLUME_TABLE[usize::from(step)]
}

pub(super) fn channel_codes(step: u8, balance: Balance) -> [u8; 2] {
    let base = volume_code(step);
    let offset = balance.offset();
    if offset > 0 {
        [base, base.saturating_sub(offset as u8)]
    } else if offset < 0 {
        [base.saturating_sub(offset.unsigned_abs()), base]
    } else {
        [base, base]
    }
}

// Use the DC04 Pro WebHID controller's order: four writes to each DAC
// followed by its corresponding 0x10/0x11 register write.
pub(super) fn volume_writes([left, right]: [u8; 2]) -> [[u8; 17]; 10] {
    [
        dac_write(0x01, 0x60, 0x09, 1, left),
        dac_write(0x02, 0x60, 0x09, 2, left),
        dac_write(0x09, 0x60, 0x07, 0, left),
        dac_write(0x0a, 0x60, 0x07, 1, left),
        store_write(LEFT_VOLUME_STORE, VOLUME_REGISTERS[0], left),
        dac_write(0x03, 0x62, 0x09, 1, right),
        dac_write(0x04, 0x62, 0x09, 2, right),
        dac_write(0x0b, 0x62, 0x07, 0, right),
        dac_write(0x0c, 0x62, 0x07, 1, right),
        store_write(0x14, VOLUME_REGISTERS[1], right),
    ]
}

pub(super) fn setting_writes(setting: DacSetting) -> [[u8; 17]; 2] {
    let (commands, register, code) = match setting {
        DacSetting::Gain(level) => (
            [0x15, 0x16],
            0x08,
            match level {
                GainLevel::Low => 0x00,
                GainLevel::Mid => 0x20,
                GainLevel::High => 0x31,
            },
        ),
        DacSetting::OutputMode(mode) => (
            [0x17, 0x18],
            0x0b,
            match mode {
                OutputMode::Normal => 0x1c,
                OutputMode::Boost => 0x1e,
            },
        ),
        DacSetting::Filter(filter) => (
            [0x11, 0x12],
            0x09,
            match filter {
                DigitalFilter::Fast => 0x42,
                DigitalFilter::Slow => 0xc2,
                DigitalFilter::LowLatencyFast => 0x02,
                DigitalFilter::LowLatencySlow => 0x82,
                DigitalFilter::Nos => 0x22,
            },
        ),
        DacSetting::EcoMode(mode) => {
            let code = match mode {
                EcoMode::Off => 0x00,
                EcoMode::On => 0x20,
            };
            return [eco_custom_write(code), store_write(0x20, 0x12, code)];
        }
    };
    [
        dac_write(commands[0], 0x60, register, 0, code),
        dac_write(commands[1], 0x62, register, 0, code),
    ]
}

// DC04 Pro WebHID writeCustomReg command 0x19 for Eco Mode.
fn eco_custom_write(code: u8) -> [u8; 17] {
    [
        0, 0x19, 0x11, 0x98, 0x2c, 0x02, 0, 0x01, code, 0, 0, 0, 0, 0, 0, 0, 0,
    ]
}

fn dac_write(command: u8, address: u8, register: u8, channel: u8, code: u8) -> [u8; 17] {
    [
        0, command, 0x11, 0x88, address, 0, 0, 5, register, 0, channel, 0, code, 0, 0, 0, 0,
    ]
}

fn store_write(command: u8, register: u8, code: u8) -> [u8; 17] {
    [
        0, command, 0x11, 0xa0, 0xa2, 0, register, 1, code, 0, 0, 0, 0, 0, 0, 0, 0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_both_setting_reports_in_vendor_order() {
        for (setting, first_cmd, second_cmd, register, code) in [
            (DacSetting::Gain(GainLevel::Low), 0x15, 0x16, 0x08, 0x00),
            (DacSetting::Gain(GainLevel::Mid), 0x15, 0x16, 0x08, 0x20),
            (DacSetting::Gain(GainLevel::High), 0x15, 0x16, 0x08, 0x31),
            (
                DacSetting::OutputMode(OutputMode::Normal),
                0x17,
                0x18,
                0x0b,
                0x1c,
            ),
            (
                DacSetting::OutputMode(OutputMode::Boost),
                0x17,
                0x18,
                0x0b,
                0x1e,
            ),
            (
                DacSetting::Filter(DigitalFilter::Fast),
                0x11,
                0x12,
                0x09,
                0x42,
            ),
            (
                DacSetting::Filter(DigitalFilter::Slow),
                0x11,
                0x12,
                0x09,
                0xc2,
            ),
            (
                DacSetting::Filter(DigitalFilter::LowLatencyFast),
                0x11,
                0x12,
                0x09,
                0x02,
            ),
            (
                DacSetting::Filter(DigitalFilter::LowLatencySlow),
                0x11,
                0x12,
                0x09,
                0x82,
            ),
            (
                DacSetting::Filter(DigitalFilter::Nos),
                0x11,
                0x12,
                0x09,
                0x22,
            ),
        ] {
            assert_eq!(
                setting_writes(setting),
                [
                    [
                        0, first_cmd, 0x11, 0x88, 0x60, 0, 0, 5, register, 0, 0, 0, code, 0, 0, 0,
                        0
                    ],
                    [
                        0, second_cmd, 0x11, 0x88, 0x62, 0, 0, 5, register, 0, 0, 0, code, 0, 0, 0,
                        0
                    ],
                ],
                "{} {}",
                setting.name(),
                setting.value()
            );
        }
    }

    #[test]
    fn builds_both_eco_mode_reports_in_vendor_order() {
        assert_eq!(
            setting_writes(DacSetting::EcoMode(EcoMode::Off)),
            [
                [
                    0x00, 0x19, 0x11, 0x98, 0x2c, 0x02, 0x00, 0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0
                ],
                [
                    0x00, 0x20, 0x11, 0xa0, 0xa2, 0x00, 0x12, 0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0
                ],
            ]
        );
        assert_eq!(
            setting_writes(DacSetting::EcoMode(EcoMode::On)),
            [
                [
                    0x00, 0x19, 0x11, 0x98, 0x2c, 0x02, 0x00, 0x01, 0x20, 0, 0, 0, 0, 0, 0, 0, 0
                ],
                [
                    0x00, 0x20, 0x11, 0xa0, 0xa2, 0x00, 0x12, 0x01, 0x20, 0, 0, 0, 0, 0, 0, 0, 0
                ],
            ]
        );
    }

    #[test]
    fn decodes_the_captured_volume_reply() {
        let mut input = [0; 32];
        input[6..10].copy_from_slice(&[0x41, 0x01, 0x5c, 0x5c]);

        assert_eq!(
            response_byte(&input, VOLUME_COMMAND).map(volume_step),
            Some(28)
        );
        assert_eq!(response_byte(&input, FPGA_COMMAND), None);
        assert_eq!(response_byte(&input[..9], VOLUME_COMMAND), None);

        input[7] = 2;
        assert_eq!(response_byte(&input, VOLUME_COMMAND), None);
        input[7] = 1;
        input[4..6].copy_from_slice(&[0xfe, 0x01]);
        assert_eq!(response_byte(&input, VOLUME_COMMAND), None);

        input[4..6].fill(0);
        input[8..10].copy_from_slice(&[0x4c, 0]);
        assert_eq!(
            response_byte(&input, VOLUME_COMMAND).map(volume_step),
            Some(37)
        );
    }

    #[test]
    fn maps_the_display_range_and_rounds_between_entries() {
        assert_eq!(volume_step(255), 0);
        assert_eq!(volume_step(154), 2);
        assert_eq!(volume_step(50), 50);
        assert_eq!(volume_step(0), 100);
    }

    #[test]
    fn accepts_write_reply_without_assuming_a_data_byte() {
        let mut input = [0; 32];
        input[6] = LEFT_VOLUME_STORE;
        assert!(matching_response(&input, LEFT_VOLUME_STORE).is_some());
        assert!(matching_response(&input, 0x14).is_none());
        assert!(response_byte(&input, LEFT_VOLUME_STORE).is_none());

        input[4..6].copy_from_slice(&[0xfe, 0x01]);
        assert!(matching_response(&input, LEFT_VOLUME_STORE).is_none());
    }

    #[test]
    fn identifies_button_event_reports_by_length_and_marker() {
        let mut button = [0; 32];
        button[4..6].copy_from_slice(&[0xfe, 0x01]);
        assert!(is_button_event(&button));

        let mut short = [0; 31];
        short[4..6].copy_from_slice(&[0xfe, 0x01]);
        assert!(!is_button_event(&short));

        let mut long = [0; 33];
        long[4..6].copy_from_slice(&[0xfe, 0x01]);
        assert!(!is_button_event(&long));

        let mut wrong_second = [0; 32];
        wrong_second[4..6].copy_from_slice(&[0xfe, 0x00]);
        assert!(!is_button_event(&wrong_second));

        let mut wrong_first = [0; 32];
        wrong_first[4..6].copy_from_slice(&[0x00, 0x01]);
        assert!(!is_button_event(&wrong_first));

        let mut volume_reply = [0; 32];
        volume_reply[6..10].copy_from_slice(&[0x41, 0x01, 0x5c, 0x5c]);
        assert!(!is_button_event(&volume_reply));
    }

    #[test]
    fn computes_channel_codes_for_balance_offsets_and_zero_clamping() {
        let b = |offset| Balance::new(offset).unwrap();
        assert_eq!(channel_codes(28, Balance::CENTER), [0x5c, 0x5c]);
        assert_eq!(channel_codes(28, b(-3)), [0x59, 0x5c]);
        assert_eq!(channel_codes(28, b(3)), [0x5c, 0x59]);
        assert_eq!(channel_codes(28, b(-10)), [0x52, 0x5c]);
        assert_eq!(channel_codes(28, b(10)), [0x5c, 0x52]);

        assert_eq!(channel_codes(95, b(10)), [5, 0]);
        assert_eq!(channel_codes(95, b(-10)), [0, 5]);
        assert_eq!(channel_codes(1, Balance::CENTER), [0x9b, 0x9b]);
        assert_eq!(channel_codes(1, b(-3)), [0x98, 0x9b]);
        assert_eq!(channel_codes(1, b(10)), [0x9b, 0x91]);
    }
}

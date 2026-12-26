//! The buttons on a Vizio XRT281 remote, and the codes that remote sends.
//!
//! The remote speaks Bluetooth HID. Linux turns each press into a key event
//! plus a scan code. The scan code is what we trust, because a few buttons
//! share one Linux key name and the scan code is still unique.
//!
//! The numbers come from the XRT281 Bluetooth key table (HID usage page 0x07,
//! the keyboard page) and from Linux's `hid_keyboard` table in
//! `drivers/hid/hid-input.c`, which is how the kernel names those usages.

/// Keyboard usage page, shifted the way Linux puts it in a scan code.
const KEYBOARD_PAGE: u32 = 0x0007_0000;

/// Linux reports this when it has no real name for the key.
/// The scan code is then the only way to tell buttons apart.
const KEY_UNKNOWN: u16 = 240;

/// One physical button we already know about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownButton {
    pub name: &'static str,
    /// HID usage on the keyboard page. Combined with [`KEYBOARD_PAGE`] to make the scan code.
    usage: u8,
    pub what: &'static str,
}

/// Every button in the XRT281 Bluetooth key table, in reading order.
pub const KNOWN: &[KnownButton] = &[
    KnownButton {
        name: "input",
        usage: 0x2F,
        what: "Input",
    },
    KnownButton {
        name: "power",
        usage: 0x66,
        what: "Power",
    },
    KnownButton {
        name: "disney",
        usage: 0x69,
        what: "Disney+",
    },
    KnownButton {
        name: "netflix",
        usage: 0xEB,
        what: "Netflix",
    },
    KnownButton {
        name: "prime",
        usage: 0xEA,
        what: "Prime Video",
    },
    KnownButton {
        name: "paramount",
        usage: 0x73,
        what: "Paramount+",
    },
    KnownButton {
        name: "iheart",
        usage: 0x6E,
        what: "iHeart",
    },
    KnownButton {
        name: "xumo",
        usage: 0x6F,
        what: "Xumo",
    },
    KnownButton {
        name: "mic",
        usage: 0xF0,
        what: "Microphone",
    },
    KnownButton {
        name: "watch_free",
        usage: 0xF7,
        what: "Watch Free",
    },
    KnownButton {
        name: "spotify",
        usage: 0x92,
        what: "Spotify",
    },
    KnownButton {
        name: "setup",
        usage: 0x41,
        what: "Menu / setup",
    },
    KnownButton {
        name: "up",
        usage: 0x52,
        what: "Up",
    },
    KnownButton {
        name: "down",
        usage: 0x51,
        what: "Down",
    },
    KnownButton {
        name: "left",
        usage: 0x50,
        what: "Left",
    },
    KnownButton {
        name: "right",
        usage: 0x4F,
        what: "Right",
    },
    KnownButton {
        name: "ok",
        usage: 0x28,
        what: "OK",
    },
    KnownButton {
        name: "back",
        usage: 0x29,
        what: "Back",
    },
    KnownButton {
        name: "home",
        usage: 0x4A,
        what: "Home",
    },
    KnownButton {
        name: "star",
        usage: 0xC0,
        what: "Star",
    },
    KnownButton {
        name: "volume_down",
        usage: 0x81,
        what: "Volume down",
    },
    KnownButton {
        name: "volume_up",
        usage: 0x80,
        what: "Volume up",
    },
    KnownButton {
        name: "mute",
        usage: 0x7F,
        what: "Mute",
    },
];

impl KnownButton {
    pub fn scan(self) -> u32 {
        KEYBOARD_PAGE | u32::from(self.usage)
    }

    /// The Linux key code the kernel will emit, or 0 if Linux drops the key.
    pub fn linux_key(self) -> u16 {
        u16::from(HID_KEYBOARD[self.usage as usize])
    }
}

pub fn known(name: &str) -> Option<&'static KnownButton> {
    KNOWN.iter().find(|button| button.name == name)
}

/// A short name for a Linux key code, for messages. Not a full keymap.
pub fn linux_key_name(code: u16) -> String {
    let name = match code {
        1 => "escape",
        28 => "enter",
        26 => "left brace",
        66 => "f8",
        102 => "home",
        103 => "up",
        105 => "left",
        106 => "right",
        108 => "down",
        113 => "mute",
        114 => "volume down",
        115 => "volume up",
        116 => "power",
        150 => "www",
        163 => "next track",
        165 => "previous track",
        176 => "edit",
        184 => "f14",
        189 => "f19",
        190 => "f20",
        194 => "f24",
        KEY_UNKNOWN => "unknown",
        _ => return format!("key {code}"),
    };
    name.to_string()
}

pub fn format_scan(scan: u32) -> String {
    format!("{scan:08x}")
}

pub fn parse_scan(text: &str) -> Result<u32, String> {
    let text = text
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    u32::from_str_radix(text, 16)
        .map_err(|_| format!("\"{text}\" is not a scan code. Use eight hex digits from `./remote learn`, like 00070052."))
}

/// Linux `hid_keyboard[usage]`. 0 means the kernel drops the key.
/// 240 means the kernel reports KEY_UNKNOWN and the scan code still matters.
#[rustfmt::skip]
const HID_KEYBOARD: [u8; 256] = [
      0,  0,  0,  0, 30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38,
     50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44,  2,  3,
      4,  5,  6,  7,  8,  9, 10, 11, 28,  1, 14, 15, 57, 12, 13, 26,
     27, 43, 43, 39, 40, 41, 51, 52, 53, 58, 59, 60, 61, 62, 63, 64,
     65, 66, 67, 68, 87, 88, 99, 70,119,110,102,104,111,107,109,106,
    105,108,103, 69, 98, 55, 74, 78, 96, 79, 80, 81, 75, 76, 77, 71,
     72, 73, 82, 83, 86,127,116,117,183,184,185,186,187,188,189,190,
    191,192,193,194,134,138,130,132,128,129,131,137,133,135,136,113,
    115,114,240,240,240,121,240, 89, 93,124, 92, 94, 95,240,240,240,
    122,123, 90, 91, 85,240,240,240,240,240,240,240,111,240,240,240,
    240,240,240,240,240,240,240,240,240,240,240,240,240,240,240,240,
    240,240,240,240,240,240,179,180,240,240,240,240,240,240,240,240,
    240,240,240,240,240,240,240,240,240,240,240,240,240,240,240,240,
    240,240,240,240,240,240,240,240,111,240,240,240,240,240,240,240,
     29, 42, 56,125, 97, 54,100,126,164,166,165,163,161,115,114,113,
    150,158,159,128,136,177,178,176,142,152,173,140,240,240,240,240,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_and_ok_match_the_kernel_table() {
        assert_eq!(known("ok").unwrap().linux_key(), 28);
        assert_eq!(known("back").unwrap().linux_key(), 1);
        assert_eq!(known("up").unwrap().linux_key(), 103);
        assert_eq!(known("down").unwrap().linux_key(), 108);
        assert_eq!(known("left").unwrap().linux_key(), 105);
        assert_eq!(known("right").unwrap().linux_key(), 106);
        assert_eq!(known("volume_up").unwrap().linux_key(), 115);
        assert_eq!(known("volume_down").unwrap().linux_key(), 114);
        assert_eq!(known("mute").unwrap().linux_key(), 113);
        assert_eq!(known("power").unwrap().linux_key(), 116);
        assert_eq!(known("netflix").unwrap().linux_key(), 163);
        assert_eq!(known("star").unwrap().linux_key(), KEY_UNKNOWN);
    }

    #[test]
    fn every_known_button_is_delivered_by_linux() {
        for button in KNOWN {
            assert_ne!(
                button.linux_key(),
                0,
                "{} would be dropped by Linux",
                button.name
            );
        }
    }

    #[test]
    fn scan_codes_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for button in KNOWN {
            assert!(
                seen.insert(button.scan()),
                "duplicate scan for {}",
                button.name
            );
        }
    }

    #[test]
    fn scan_round_trip() {
        let scan = known("up").unwrap().scan();
        assert_eq!(format_scan(scan), "00070052");
        assert_eq!(parse_scan("00070052").unwrap(), scan);
        assert_eq!(parse_scan("0x00070052").unwrap(), scan);
    }
}

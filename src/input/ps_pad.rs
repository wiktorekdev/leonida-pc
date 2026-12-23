//! DualShock 4 and DualSense reports. XInput does not see these pads, so the port reads them itself.

use super::{Pad, button};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    DualShock4,
    DualSense,
}

impl Model {
    pub fn from_ids(vendor: u16, product: u16) -> Option<Self> {
        match (vendor, product) {
            (0x054c, 0x05c4 | 0x09cc | 0x0ba0) => Some(Self::DualShock4),
            (0x054c, 0x0ce6 | 0x0df2) => Some(Self::DualSense),
            _ => None,
        }
    }

    /// `None` for a report that holds no input.
    pub fn parse(self, report: &[u8]) -> Option<Pad> {
        // Offsets of the sticks, the triggers and the buttons. Over Bluetooth a DualSense starts out with the
        // DualShock's short report.
        let (sticks, triggers, buttons) = match (self, report.first()?, report.len()) {
            (Self::DualSense, 0x01, 64..) => (1, 5, 8),
            (Self::DualSense, 0x31, 12..) => (2, 6, 9),
            (_, 0x01, 10..) => (1, 8, 5),
            (Self::DualShock4, 0x11, 12..) => (3, 10, 7),
            _ => return None,
        };
        let pair = |at: usize| [report[at], report[at + 1]];
        let [low, high] = pair(buttons);
        const DIRECTIONS: [u32; 8] = [
            button::UP,
            button::UP | button::RIGHT,
            button::RIGHT,
            button::RIGHT | button::DOWN,
            button::DOWN,
            button::DOWN | button::LEFT,
            button::LEFT,
            button::LEFT | button::UP,
        ];
        let mut pressed = DIRECTIONS.get((low & 15) as usize).copied().unwrap_or(0);
        for (byte, bit, name) in [
            (low, 0x10, button::SQUARE),
            (low, 0x20, button::CROSS),
            (low, 0x40, button::CIRCLE),
            (low, 0x80, button::TRIANGLE),
            (high, 0x01, button::L1),
            (high, 0x02, button::R1),
            (high, 0x04, button::L2),
            (high, 0x08, button::R2),
            (high, 0x20, button::OPTIONS),
            (high, 0x40, button::L3),
            (high, 0x80, button::R3),
        ] {
            if byte & bit != 0 {
                pressed |= name;
            }
        }
        Some(Pad { buttons: pressed, left: pair(sticks), right: pair(sticks + 2), triggers: pair(triggers) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models() {
        assert_eq!(Model::from_ids(0x054c, 0x09cc), Some(Model::DualShock4));
        assert_eq!(Model::from_ids(0x054c, 0x0ce6), Some(Model::DualSense));
        assert_eq!(Model::from_ids(0x045e, 0x0ce6), None);
    }

    #[test]
    fn reports() {
        // Up and left, cross, L1, R3; both triggers a little.
        let expected = Pad {
            buttons: button::UP | button::LEFT | button::CROSS | button::L1 | button::R3,
            left: [1, 2],
            right: [3, 4],
            triggers: [5, 6],
        };
        let (buttons, sticks, triggers) = ([0x27, 0x81], [1, 2, 3, 4], [5, 6]);
        let report = |id: u8, size: usize, parts: [(usize, &[u8]); 3]| {
            let mut report = vec![0; size];
            report[0] = id;
            for (at, bytes) in parts {
                report[at..at + bytes.len()].copy_from_slice(bytes);
            }
            report
        };
        let short = report(1, 10, [(1, &sticks), (5, &buttons), (8, &triggers)]);
        assert_eq!(Model::DualShock4.parse(&short), Some(expected));
        assert_eq!(Model::DualSense.parse(&short), Some(expected));
        let usb = report(1, 64, [(1, &sticks), (5, &triggers), (8, &buttons)]);
        assert_eq!(Model::DualSense.parse(&usb), Some(expected));
        let ds4_bluetooth = report(0x11, 78, [(3, &sticks), (7, &buttons), (10, &triggers)]);
        assert_eq!(Model::DualShock4.parse(&ds4_bluetooth), Some(expected));
        let ds5_bluetooth = report(0x31, 78, [(2, &sticks), (6, &triggers), (9, &buttons)]);
        assert_eq!(Model::DualSense.parse(&ds5_bluetooth), Some(expected));
        assert_eq!(Model::DualSense.parse(&[5; 64]), None);
        assert_eq!(Model::DualSense.parse(&[]), None);
    }
}

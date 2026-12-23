//! Controllers and keyboard as the menu wants them: one PS5 pad.

pub mod keys;
pub mod names;
pub mod ps_pad;

/// Bits of a PS5 pad's buttons.
pub mod button {
    pub const L3: u32 = 0x0002;
    pub const R3: u32 = 0x0004;
    pub const OPTIONS: u32 = 0x0008;
    pub const UP: u32 = 0x0010;
    pub const RIGHT: u32 = 0x0020;
    pub const DOWN: u32 = 0x0040;
    pub const LEFT: u32 = 0x0080;
    pub const L2: u32 = 0x0100;
    pub const R2: u32 = 0x0200;
    pub const L1: u32 = 0x0400;
    pub const R1: u32 = 0x0800;
    pub const TRIANGLE: u32 = 0x1000;
    pub const CIRCLE: u32 = 0x2000;
    pub const CROSS: u32 = 0x4000;
    pub const SQUARE: u32 = 0x8000;
}

/// Sticks rest at 128, triggers at 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u32,
    pub left: [u8; 2],
    pub right: [u8; 2],
    pub triggers: [u8; 2],
}

impl Default for Pad {
    fn default() -> Self {
        Self { buttons: 0, left: [128; 2], right: [128; 2], triggers: [0; 2] }
    }
}

/// XInput buttons and what they are on a PS5 pad.
const XBOX: [(u16, u32); 13] = [
    (0x0001, button::UP),
    (0x0002, button::DOWN),
    (0x0004, button::LEFT),
    (0x0008, button::RIGHT),
    (0x0010, button::OPTIONS),
    (0x0040, button::L3),
    (0x0080, button::R3),
    (0x0100, button::L1),
    (0x0200, button::R1),
    (0x1000, button::CROSS),
    (0x2000, button::CIRCLE),
    (0x4000, button::SQUARE),
    (0x8000, button::TRIANGLE),
];
const TRIGGER_PRESSED: u8 = 30;

impl Pad {
    /// From an XInput state. Its vertical axes point the other way.
    pub fn from_xbox(buttons: u16, triggers: [u8; 2], left: [i16; 2], right: [i16; 2]) -> Self {
        let axis = |value: i16| ((value >> 8) + 128) as u8;
        let stick = |[x, y]: [i16; 2]| [axis(x), 255 - axis(y)];
        let mut pad = Self { buttons: 0, left: stick(left), right: stick(right), triggers };
        pad.buttons = XBOX.iter().filter(|(xbox, _)| buttons & xbox != 0).map(|(_, ps)| ps).sum();
        for (value, bit) in triggers.into_iter().zip([button::L2, button::R2]) {
            if value > TRIGGER_PRESSED {
                pad.buttons |= bit;
            }
        }
        pad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xbox_pad() {
        let pad = Pad::from_xbox(0x1101, [0, 200], [0, 32767], [-32768, 0]);
        assert_eq!(pad.buttons, button::UP | button::L1 | button::CROSS | button::R2);
        assert_eq!((pad.left, pad.right), ([128, 0], [0, 127]));
    }
}

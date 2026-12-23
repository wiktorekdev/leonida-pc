//! The keyboard as a pad.

use super::button;

/// Virtual key codes and the buttons they stand for while the menu is open.
pub const NAVIGATION: [(i32, u32); 13] = [
    (0x26, button::UP),
    (0x27, button::RIGHT),
    (0x28, button::DOWN),
    (0x25, button::LEFT),
    (0x0d, button::CROSS),    // Enter
    (0x08, button::CIRCLE),   // Backspace
    (0x21, button::L1),       // Page Up
    (0x22, button::R1),       // Page Down
    (0x24, button::L2),       // Home
    (0x23, button::R2),       // End
    (0x2d, button::SQUARE),   // Insert
    (0x2e, button::TRIANGLE), // Delete
    (0x71, button::L3),       // F2
];
pub const TOGGLE: i32 = 0x73; // F4
pub const ALT: i32 = 0x12;

/// The buttons that open and close the menu.
#[derive(Clone, Copy, Debug)]
pub struct Combo {
    /// As it is now. The menu's setup page changes it before it is saved.
    pub current: u32,
    pub saved: u32,
}

/// Joins the pad with the keyboard. Navigation keys only count while the menu is `open`, and must not add up to the
/// combo. `toggle` presses it.
pub fn merge(pad: u32, keys: u32, open: bool, toggle: bool, combo: Combo) -> u32 {
    if toggle {
        return pad | combo.current;
    }
    let all = pad | keys;
    let pressed = |combo: u32| all & combo == combo;
    if !open || pressed(combo.current) || pressed(combo.saved) { pad } else { all }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_and_combo() {
        const COMBO: Combo = Combo { current: button::R3 | button::RIGHT, saved: button::L1 | button::DOWN };
        assert_eq!(merge(button::UP, button::DOWN, false, false, COMBO), button::UP, "closed: the pad alone");
        assert_eq!(merge(button::UP, button::CROSS, true, false, COMBO), button::UP | button::CROSS);
        assert_eq!(merge(0, 0, false, true, COMBO), COMBO.current);
        assert_eq!(merge(button::R3, button::RIGHT, true, false, COMBO), button::R3, "keys never complete the combo");
        assert_eq!(merge(0, button::L1 | button::DOWN, true, false, COMBO), 0, "nor the saved one");
        assert_eq!(merge(COMBO.current, 0, true, false, COMBO), COMBO.current);
    }
}

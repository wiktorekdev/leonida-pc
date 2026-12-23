//! Text entry with a pad or a keyboard. The console has a system keyboard for this. Here it is a page of the menu:
//! the text, four rows of keys, and rows for what a pad button also does.

use crate::input::{Pad, button};
use std::time::{Duration, Instant};

pub const COLUMNS: usize = 10;
const KEYS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm_.,"];
/// What the other keys turn into with capitals.
const CAPITALS: [(char, char); 14] = [
    ('1', '!'),
    ('2', '@'),
    ('3', '#'),
    ('4', '$'),
    ('5', '%'),
    ('6', '&'),
    ('7', '*'),
    ('8', '('),
    ('9', ')'),
    ('0', '?'),
    ('-', '+'),
    ('_', '/'),
    ('.', ':'),
    (',', '\''),
];

/// Rows of the page.
pub const TEXT_ROW: usize = 0;
pub const KEY_ROWS: std::ops::Range<usize> = 1..5;
pub const ACTIONS: [Input; 5] = [Input::Character(' '), Input::Delete, Input::Capitals, Input::Accept, Input::Cancel];
pub const ROWS: usize = KEY_ROWS.end + ACTIONS.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Up,
    Down,
    Left,
    Right,
    /// Whatever the pad has selected.
    Press,
    Character(char),
    /// Before and after the caret.
    Delete,
    DeleteNext,
    Capitals,
    CaretLeft,
    CaretRight,
    Start,
    End,
    Accept,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Cancelled,
}

/// Room for the text in the menu, in bytes.
const MAX_BYTES: usize = 159;

#[derive(Clone, Debug)]
pub struct Entry {
    title: String,
    text: Vec<char>,
    caret: usize,
    /// In UTF-16 units, as the console counts.
    limit: usize,
    capitals: bool,
    row: usize,
    column: usize,
    keyboard: bool,
}

impl Entry {
    pub fn new(title: String, text: &str, limit: usize) -> Self {
        let mut entry = Self {
            title,
            text: Vec::new(),
            caret: 0,
            limit: if limit == 0 { MAX_BYTES } else { limit },
            capitals: false,
            row: KEY_ROWS.start + 1,
            column: 0,
            keyboard: false,
        };
        text.chars().for_each(|c| entry.insert(c));
        entry
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    /// Length and limit, for the player.
    pub fn length(&self) -> (usize, usize) {
        (self.units(), self.limit.min(MAX_BYTES))
    }

    fn units(&self) -> usize {
        self.text.iter().map(|c| c.len_utf16()).sum()
    }

    /// The part of the text around the caret that fits `width` characters, split at the caret.
    pub fn visible(&self, width: usize) -> (String, String) {
        let from = self.caret.saturating_sub(width);
        let to = (from + width).min(self.text.len());
        (self.text[from..self.caret].iter().collect(), self.text[self.caret..to].iter().collect())
    }

    /// The selected row, and the column in a row of keys. Someone who types needs no selection.
    pub fn selected(&self) -> Option<(usize, usize)> {
        (!self.keyboard).then_some((self.row, self.column))
    }

    pub fn has_capitals(&self) -> bool {
        self.capitals
    }

    pub fn uses_keyboard(&self) -> bool {
        self.keyboard
    }

    pub fn key(&self, row: usize, column: usize) -> char {
        let key = KEYS[row - KEY_ROWS.start].as_bytes()[column] as char;
        if !self.capitals {
            return key;
        }
        CAPITALS.iter().find(|(plain, _)| *plain == key).map_or(key.to_ascii_uppercase(), |(_, capital)| *capital)
    }

    /// From the keyboard.
    pub fn type_in(&mut self, input: Input) -> Option<Outcome> {
        self.keyboard = true;
        self.apply(input)
    }

    /// From the pad.
    pub fn press(&mut self, input: Input) -> Option<Outcome> {
        self.keyboard = false;
        self.apply(input)
    }

    fn apply(&mut self, input: Input) -> Option<Outcome> {
        let in_keys = KEY_ROWS.contains(&self.row);
        match input {
            Input::Up => self.row = if self.row == KEY_ROWS.start { ROWS - 1 } else { self.row - 1 },
            Input::Down => self.row = if self.row == ROWS - 1 { KEY_ROWS.start } else { self.row + 1 },
            Input::Left if in_keys => self.column = (self.column + COLUMNS - 1) % COLUMNS,
            Input::Right if in_keys => self.column = (self.column + 1) % COLUMNS,
            Input::Left | Input::Right => {}
            Input::Press if in_keys => self.insert(self.key(self.row, self.column)),
            Input::Press => return self.apply(ACTIONS[self.row - KEY_ROWS.end]),
            Input::Character(c) => self.insert(c),
            Input::Delete => {
                if self.caret > 0 {
                    self.caret -= 1;
                    self.text.remove(self.caret);
                }
            }
            Input::DeleteNext => {
                if self.caret < self.text.len() {
                    self.text.remove(self.caret);
                }
            }
            Input::Capitals => self.capitals = !self.capitals,
            Input::CaretLeft => self.caret = self.caret.saturating_sub(1),
            Input::CaretRight => self.caret = (self.caret + 1).min(self.text.len()),
            Input::Start => self.caret = 0,
            Input::End => self.caret = self.text.len(),
            Input::Accept => return Some(Outcome::Accepted),
            Input::Cancel => return Some(Outcome::Cancelled),
        }
        None
    }

    fn insert(&mut self, c: char) {
        let bytes: usize = self.text.iter().map(|c| c.len_utf8()).sum();
        let fits = self.units() + c.len_utf16() <= self.limit && bytes + c.len_utf8() <= MAX_BYTES;
        if fits && !c.is_control() {
            self.text.insert(self.caret, c);
            self.caret += 1;
        }
    }
}

/// Turns what is held down on a pad into inputs, repeating those that make sense to hold.
pub struct PadKeys {
    held: u32,
    repeat: Option<(Input, Instant)>,
}

const FIRST_REPEAT: Duration = Duration::from_millis(350);
const NEXT_REPEAT: Duration = Duration::from_millis(80);

/// The buttons, what they do, and whether holding one repeats it.
const BUTTONS: [(u32, Input, bool); 12] = [
    (button::UP, Input::Up, true),
    (button::DOWN, Input::Down, true),
    (button::LEFT, Input::Left, true),
    (button::RIGHT, Input::Right, true),
    (button::CROSS, Input::Press, false),
    (button::SQUARE, Input::Delete, true),
    (button::TRIANGLE, Input::Character(' '), false),
    (button::L3, Input::Capitals, false),
    (button::L1, Input::CaretLeft, true),
    (button::R1, Input::CaretRight, true),
    (button::OPTIONS, Input::Accept, false),
    (button::CIRCLE, Input::Cancel, false),
];

impl PadKeys {
    /// What is down already, like the button that chose the row, only counts once it is pressed again.
    pub fn new() -> Self {
        Self { held: u32::MAX, repeat: None }
    }

    /// At most one input for each reading of the pad.
    pub fn read(&mut self, pad: &Pad, now: Instant) -> Option<Input> {
        let down = pad.buttons | stick_directions(pad.left);
        let new = down & !self.held;
        self.held = down;
        if let Some(&(_, input, repeats)) = BUTTONS.iter().find(|(button, ..)| new & button != 0) {
            self.repeat = repeats.then_some((input, now + FIRST_REPEAT));
            return Some(input);
        }
        let (input, due) = self.repeat?;
        if !BUTTONS.iter().any(|(button, held, _)| *held == input && down & button != 0) {
            self.repeat = None;
            return None;
        }
        (now >= due).then(|| {
            self.repeat = Some((input, now + NEXT_REPEAT));
            input
        })
    }
}

impl Default for PadKeys {
    fn default() -> Self {
        Self::new()
    }
}

fn stick_directions([x, y]: [u8; 2]) -> u32 {
    const LOW: u8 = 48;
    const HIGH: u8 = 208;
    let one = |value: u8, low: u32, high: u32| match value {
        ..LOW => low,
        HIGH.. => high,
        _ => 0,
    };
    one(x, button::LEFT, button::RIGHT) | one(y, button::UP, button::DOWN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str, limit: usize) -> Entry {
        Entry::new("Name".to_owned(), text, limit)
    }

    #[test]
    fn types_with_the_pad() {
        let mut e = entry("", 0);
        assert_eq!(e.selected(), Some((2, 0)));
        for input in [Input::Press, Input::Left, Input::Press, Input::Down, Input::Capitals, Input::Press] {
            assert_eq!(e.press(input), None);
        }
        assert_eq!(e.text(), "qp+");
        for input in [Input::Down, Input::Down, Input::Press, Input::Down, Input::Press, Input::Press] {
            assert_eq!(e.press(input), None); // space, then delete twice
        }
        assert_eq!(e.text(), "qp");
        assert_eq!(e.press(Input::Down), None);
        assert_eq!(e.press(Input::Press), None);
        assert!(!e.has_capitals());
        e.press(Input::Down);
        assert_eq!(e.press(Input::Press), Some(Outcome::Accepted));
        e.press(Input::Down);
        assert_eq!(e.press(Input::Press), Some(Outcome::Cancelled));
        e.press(Input::Down);
        assert_eq!(e.selected(), Some((1, 9)), "the last row leads to the first keys");
        e.press(Input::Up);
        assert_eq!(e.selected(), Some((9, 9)));
        e.press(Input::Left);
        assert_eq!(e.selected(), Some((9, 9)), "a row without keys has no columns");
    }

    #[test]
    fn edits_at_the_caret() {
        let mut e = entry("abc", 10);
        for input in [Input::CaretLeft, Input::Character('ż'), Input::Start, Input::DeleteNext, Input::Delete] {
            e.type_in(input);
        }
        assert_eq!((e.text().as_str(), e.visible(2)), ("bżc", (String::new(), "bż".to_owned())));
        e.type_in(Input::End);
        e.type_in(Input::CaretRight);
        assert_eq!(e.visible(2), ("żc".to_owned(), String::new()));
        assert_eq!(e.selected(), None);
        e.press(Input::Up);
        assert!(e.selected().is_some());
    }

    #[test]
    fn keeps_to_the_limits() {
        let mut e = entry("abcdef", 4);
        assert_eq!((e.text().as_str(), e.length()), ("abcd", (4, 4)));
        e.type_in(Input::Delete);
        e.type_in(Input::Character('🚗'));
        assert_eq!(e.text(), "abc", "two units do not fit into one");
        e.type_in(Input::Character('\n'));
        assert_eq!(e.text(), "abc");
        let e = entry(&"ż".repeat(200), 500);
        assert_eq!(e.text().len(), 158);
        assert_eq!(e.length().1, 159);
    }

    #[test]
    fn repeats_held_buttons() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let pad = |buttons| Pad { buttons, ..Pad::default() };
        let mut keys = PadKeys::new();
        assert_eq!(keys.read(&pad(button::CROSS), at(0)), None, "still down from before");
        assert_eq!(keys.read(&pad(0), at(10)), None);
        assert_eq!(keys.read(&pad(button::CROSS), at(20)), Some(Input::Press));
        assert_eq!(keys.read(&pad(button::CROSS), at(900)), None);
        let down = Pad { left: [128, 255], ..Pad::default() };
        assert_eq!(keys.read(&down, at(1000)), Some(Input::Down));
        assert_eq!(keys.read(&down, at(1300)), None);
        assert_eq!(keys.read(&down, at(1360)), Some(Input::Down));
        assert_eq!(keys.read(&down, at(1400)), None);
        assert_eq!(keys.read(&down, at(1450)), Some(Input::Down));
        assert_eq!(keys.read(&pad(0), at(1500)), None);
        assert_eq!(keys.read(&pad(0), at(9000)), None);
    }
}

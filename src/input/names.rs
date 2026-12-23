//! Button names in the menu's texts.
//!
//! The menu writes `~INPUT_SCRIPT_x~` and the game draws the pad's button there. With the keyboard in use the game
//! would show its own key bindings, which are not the menu's keys.

const TOKEN: &str = "~INPUT_SCRIPT_";

const KEYS: [(&str, &str); 7] =
    [("LB", "PgUp"), ("RB", "PgDn"), ("LT", "Home"), ("RT", "End"), ("LS", "F2"), ("RLEFT", "Ins"), ("RUP", "Del")];

/// For combos of pad buttons, which have no keys. A text with `RS` in it is one.
const BUTTONS: [(&str, &str); 14] = [
    ("RS", "R3"),
    ("LS", "L3"),
    ("LB", "LB"),
    ("RB", "RB"),
    ("LT", "LT"),
    ("RT", "RT"),
    ("RLEFT", "X"),
    ("RUP", "Y"),
    ("RDOWN", "A"),
    ("RRIGHT", "B"),
    ("PAD_RIGHT", "D-pad Right"),
    ("PAD_LEFT", "D-pad Left"),
    ("PAD_UP", "D-pad Up"),
    ("PAD_DOWN", "D-pad Down"),
];

/// Replaces the tokens with the port's keys. A token without a key stays for the game to draw.
pub fn for_keyboard(text: &str) -> String {
    let names: &[(&str, &str)] = if text.contains("~INPUT_SCRIPT_RS~") { &BUTTONS } else { &KEYS };
    let mut parts = text.split(TOKEN);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let name = part
            .split_once('~')
            .and_then(|(token, rest)| names.iter().find(|(known, _)| *known == token).map(|(_, name)| (*name, rest)));
        match name {
            Some((name, rest)) => out.extend([name, rest]),
            None => out.extend([TOKEN, part]),
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Xbox,
    PlayStation,
}

/// Names of the menu's combo. It stores the two buttons as indexes into its own lists.
pub fn combo(first: u32, second: u32, family: Family) -> String {
    let (firsts, seconds) = match family {
        Family::Xbox => {
            (["D-pad Right", "D-pad Left", "D-pad Up", "D-pad Down", "LB", "LT", "LS"], ["RS", "RB", "RT", "X", "Y"])
        }
        Family::PlayStation => (
            ["D-pad Right", "D-pad Left", "D-pad Up", "D-pad Down", "L1", "L2", "L3"],
            ["R3", "R1", "R2", "Square", "Triangle"],
        ),
    };
    let pick = |names: &[&'static str], index: u32| *names.get(index as usize).unwrap_or(&names[0]);
    format!("{} + {}", pick(&seconds, second), pick(&firsts, first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        assert_eq!(for_keyboard("Press ~INPUT_SCRIPT_RUP~ to delete"), "Press Del to delete");
        assert_eq!(for_keyboard("~INPUT_SCRIPT_RS~ + ~INPUT_SCRIPT_PAD_RIGHT~"), "R3 + D-pad Right");
        assert_eq!(for_keyboard("~INPUT_SCRIPT_RDOWN~ ~x~ ~INPUT_SCRIPT_"), "~INPUT_SCRIPT_RDOWN~ ~x~ ~INPUT_SCRIPT_");
        assert_eq!(for_keyboard("zażółć"), "zażółć");
    }

    #[test]
    fn combos() {
        assert_eq!(combo(0, 0, Family::Xbox), "RS + D-pad Right");
        assert_eq!(combo(4, 3, Family::PlayStation), "Square + L1");
        assert_eq!(combo(99, 99, Family::Xbox), "RS + D-pad Right");
    }
}

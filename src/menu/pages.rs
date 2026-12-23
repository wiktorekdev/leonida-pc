//! Takes the parts that cannot work here off the menu's pages.
//!
//! Pages and actions keep their numbers, so saved shortcuts keep their meaning. The menu checks that rows and
//! titles stay inside its image, so rows only ever move within their own page.

use super::image::{u32_at, u64_at};
use super::port::Edit;
use crate::addresses::{MENU_BASE, menu};

const ROW: usize = 64;
/// Columns of a row that hold pointers.
const POINTERS: [usize; 4] = [1, 2, 5, 6];

/// Radio, engine sounds, own pictures, web browser and TV, AirPlay, Leonida Player, VI2GETHER, patches of the
/// console's game code, Lua plugins.
pub const HIDDEN: &[u32] = &[
    105, 108, 109, 122, 141, 142, 143, 144, 145, 146, 147, 151, 152, 153, 154, 155, 162, 163, 164, 170, 171, 172, 173,
    174, 188, 198, 199, 200, 201, 202, 203, 204, 228,
];
/// The theme page has the way to the pictures in between.
pub const THEME: u32 = 53;
pub const THEME_PICTURES: u32 = 4;
pub const THEME_ROWS: u32 = 8;

pub fn edits(image: &[u8]) -> Vec<Edit> {
    let mut edits = Vec::new();
    let pages = Pages { image };
    let without = |page: usize, labels: &[&str]| -> Vec<_> {
        let rows: Vec<_> = pages.rows(page).filter(|row| !labels.contains(&pages.label(row))).collect();
        assert_eq!(rows.len() + labels.len(), pages.rows(page).len(), "page {page} lacks one of {labels:?}");
        rows
    };
    let mut drop = |page, labels: &[&str]| edits.extend(pages.replace(page, &without(page, labels)));
    drop(0, &["Game Mods Menu", "Plugin Loader Menu"]);
    drop(36, &["Water force field", "Force field size (m)"]);
    drop(37, &["Change engine sound"]);
    drop(227, &["CPU temperature", "GPU temperature", "Fan speed", "Temperature unit"]); // the console's sensors
    // The console loader applies the rest of this page. These two act inside the menu, and the notification
    // settings are otherwise only reachable through the debug menu.
    let kept = [(192, "No Vignette"), (192, "First person"), (1, "Notification Menu")]
        .map(|(page, label)| pages.row(page, label));
    edits.extend(pages.replace(192, &kept));
    edits.extend(HIDDEN.iter().map(|&page| Edit::new(menu::PAGES + 24 * page as usize, vec![0; 24])));
    edits
}

struct Pages<'a> {
    image: &'a [u8],
}

impl<'a> Pages<'a> {
    fn rows(&self, page: usize) -> std::slice::Iter<'a, [u8; ROW]> {
        let header = menu::PAGES + 24 * page;
        let first = u64_at(self.image, header) as usize;
        let count = u32_at(self.image, header + 8) as usize;
        self.image[first..first + ROW * count].as_chunks().0.iter()
    }

    fn row(&self, page: usize, label: &str) -> &'a [u8; ROW] {
        self.rows(page).find(|row| self.label(row) == label).expect(label)
    }

    fn label(&self, row: &[u8; ROW]) -> &'a str {
        let text = &self.image[u64_at(row, 8) as usize..];
        let end = text.iter().position(|&b| b == 0).unwrap_or(0);
        std::str::from_utf8(&text[..end]).unwrap_or_default()
    }

    /// The image is relocated before these edits, so pointers carry the base already.
    fn replace(&self, page: usize, rows: &[&[u8; ROW]]) -> [Edit; 2] {
        let header = menu::PAGES + 24 * page;
        let room = self.rows(page).len();
        let mut data: Vec<_> = rows.iter().map(|row| **row).collect();
        assert!(data.len() <= room);
        for row in &mut data {
            for column in POINTERS {
                let value = u64_at(row, 8 * column);
                if value != 0 {
                    row[8 * column..8 * column + 8].copy_from_slice(&(value + MENU_BASE).to_le_bytes());
                }
            }
        }
        data.resize(room, [0; ROW]);
        let first = u64_at(self.image, header) as usize;
        [Edit::new(first, data.concat()), Edit::new(header + 8, (rows.len() as u32).to_le_bytes().to_vec())]
    }
}

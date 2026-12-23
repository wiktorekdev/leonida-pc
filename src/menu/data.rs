//! Reads from the data files that ship with the menu: animation names, tables, spawn lists and models. On the
//! console the loader's helper answers these requests.

use super::image::u32_at;

/// Files in the order the menu numbers them.
pub type Files<'a> = [&'a [u8]; 4];

/// What the helper answers to a request that makes no sense.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused;

pub const PAGE: usize = 0x200;

/// Copies from a position packed as file number and offset. Returns how much there was.
pub fn read(files: Files, source: u32, out: &mut [u8]) -> Result<usize, Refused> {
    let file = files.get((source >> 28) as usize).ok_or(Refused)?;
    let rest = file.get((source & 0xfff_ffff) as usize..).ok_or(Refused)?;
    let size = rest.len().min(out.len());
    out[..size].copy_from_slice(&rest[..size]);
    Ok(size)
}

/// One page, with zeros after the end of the file.
pub fn read_page(files: Files, file: u32, page: u32, out: &mut [u8; PAGE]) -> Result<(), Refused> {
    let start = page as usize * PAGE;
    let rest = files.get(file as usize).and_then(|f| f.get(start..)).filter(|rest| !rest.is_empty()).ok_or(Refused)?;
    let size = rest.len().min(PAGE);
    out.fill(0);
    out[..size].copy_from_slice(&rest[..size]);
    Ok(())
}

const NAMES: usize = 64;
const NAME: usize = 32;
/// 64 hashes, and room for a name for each.
pub const NAME_REQUEST: usize = NAMES * 4 + NAMES * NAME;

/// Looks up the names of animations by hash. One that is not in the list stays empty, and the menu shows its number.
pub fn clip_names(names: &[u8], request: &mut [u8]) -> Result<(), Refused> {
    const HEADER: usize = 64;
    let word = |at: usize| u32_at(names, at) as usize;
    if request.len() != NAME_REQUEST || names.len() < HEADER || &names[..4] != b"LAN1" || word(28) != names.len() {
        return Err(Refused);
    }
    let (count, index, text) = (word(16), word(20), word(24));
    if index < HEADER || text > names.len() || index > text || count > (text - index) / 8 {
        return Err(Refused);
    }
    let (rows, text) = (names[index..index + count * 8].as_chunks::<8>().0, &names[text..]);
    let (hashes, out) = request.split_at_mut(NAMES * 4);
    out.fill(0);
    for (hash, out) in hashes.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<NAME>().0) {
        let hash = u32::from_le_bytes(*hash);
        let Ok(row) = rows.binary_search_by_key(&hash, |row| u32_at(row, 0)) else { continue };
        if hash == 0 {
            continue;
        }
        let name = text.get(u32_at(&rows[row], 4) as usize..).ok_or(Refused)?;
        let name = &name[..name.iter().position(|&b| b == 0).ok_or(Refused)?];
        let size = name.len().min(NAME - 1);
        out[..size].copy_from_slice(&name[..size]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<u8> {
        let text = b"walk\0a_name_that_is_longer_than_31_bytes\0";
        let mut file = vec![0; 64];
        file[..4].copy_from_slice(b"LAN1");
        for (at, value) in [(16, 2), (20, 64), (24, 80), (28, 80 + text.len() as u32)] {
            file[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        for word in [10u32, 0, 20, 5] {
            file.extend(word.to_le_bytes());
        }
        file.extend(text);
        file
    }

    #[test]
    fn looks_up_names() {
        let mut request = vec![0xaa; NAME_REQUEST];
        request[..256].fill(0);
        for (at, hash) in [(0, 20u32), (4, 15), (12, 10)] {
            request[at..at + 4].copy_from_slice(&hash.to_le_bytes());
        }
        clip_names(&names(), &mut request).unwrap();
        let name = |i: usize| request[256 + 32 * i..][..32].split(|&b| b == 0).next().unwrap();
        assert_eq!(name(0), b"a_name_that_is_longer_than_31_b");
        assert_eq!((name(1), name(2), name(3)), (&b""[..], &b""[..], &b"walk"[..]));
    }

    #[test]
    fn refuses_damaged_names() {
        let good = names();
        let mut request = vec![0; NAME_REQUEST];
        request[0] = 20;
        assert_eq!(clip_names(&good[..good.len() - 1], &mut request), Err(Refused));
        assert_eq!(clip_names(&good, &mut request[1..]), Err(Refused));
        for (at, value) in [(16, 3u32), (20, 60), (24, 9999), (64 + 12, 500)] {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert_eq!(clip_names(&bad, &mut request), Err(Refused), "word at {at}");
        }
    }

    #[test]
    fn reads_ranges_and_pages() {
        let file = vec![7; PAGE + 10];
        let files = [&b"abcdef"[..], &file, &[], &[]];
        let mut out = [0; 4];
        assert_eq!(read(files, 1, &mut out), Ok(4));
        assert_eq!(&out, b"bcde");
        assert_eq!(read(files, 4, &mut out), Ok(2));
        assert_eq!(read(files, 7, &mut out), Err(Refused));
        assert_eq!(read(files, 5 << 28, &mut out), Err(Refused));
        let mut page = [1; PAGE];
        read_page(files, 1, 1, &mut page).unwrap();
        assert_eq!((page[9], page[10]), (7, 0));
        assert_eq!(read_page(files, 1, 2, &mut page), Err(Refused));
        assert_eq!(read_page(files, 4, 0, &mut page), Err(Refused));
    }
}

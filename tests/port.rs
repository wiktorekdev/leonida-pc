//! Translates the real menu. Needs its file in `LEONIDA_ELF`:
//! `LEONIDA_ELF=LeonidaLoader_v0.7.1.elf cargo test -- --ignored`

use leonida::menu::image;
use leonida::menu::package::Package;
use leonida::menu::port::Port;

fn package() -> Package {
    let path = std::env::var_os("LEONIDA_ELF").expect("LEONIDA_ELF");
    Package::new(std::fs::read(path).unwrap()).expect("not the original v0.7.1")
}

#[test]
fn takes_only_the_original_file() {
    assert!(Package::new(Vec::new()).is_none());
    assert!(Package::new(vec![0; leonida::menu::package::SIZE as usize]).is_none());
}

#[test]
#[ignore = "needs LEONIDA_ELF"]
fn translates_the_menu() {
    let package = package();
    let mut menu = image::load(package.menu());
    let port = Port::new(&menu).unwrap();
    port.verify(&menu).unwrap();
    // Functions of the console's game that nobody has found on Xbox. The menu does without their results.
    assert_eq!(port.missing, [0x286_b010, 0x902_88e0, 0x512_9c90, 0x8f0_74d0, 0x3e8_ec10]);
    // Hashes and sizes that look like addresses, and comparisons with objects that do not exist here.
    assert_eq!(port.unhandled.len(), 76);

    assert!(image::seal_record(&menu).is_some());
    menu[0x1000] ^= 1;
    assert!(image::seal_record(&menu).is_none(), "a changed menu must be noticed");
}

#[test]
#[ignore = "needs LEONIDA_ELF"]
fn knows_the_animation_names() {
    use leonida::menu::data::{NAME_REQUEST, clip_names};
    let package = package();
    let names = package.data()[0];
    let word = |at: usize| u32::from_le_bytes(names[at..at + 4].try_into().unwrap());
    let (count, index, text) = (word(16) as usize, word(20) as usize, word(24) as usize);
    assert!(count > 100_000);
    for row in (0..count).step_by(997) {
        let (hash, offset) = (word(index + 8 * row), word(index + 8 * row + 4) as usize);
        let mut request = vec![0; NAME_REQUEST];
        request[..4].copy_from_slice(&hash.to_le_bytes());
        clip_names(names, &mut request).unwrap();
        let expected = names[text + offset..].split(|&b| b == 0).next().unwrap();
        let expected = &expected[..expected.len().min(31)];
        assert_eq!(request[256..288].split(|&b| b == 0).next().unwrap(), expected);
    }
}

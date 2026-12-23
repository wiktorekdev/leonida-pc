//! The menu's file requests against a temporary folder. The blocks are laid out as the menu sends them.

use leonida::saves::{Error, Service, Store};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

const MAGIC: &[u8] = b"LAG1";

struct Setup {
    root: PathBuf,
    service: Service,
}

impl Setup {
    fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("saves-{}-{number}", std::process::id()));
        let service = Service::new(Store::new(&root), |_| ());
        Self { root, service }
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.root.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap()
    }

    fn exists(&self, name: &str) -> bool {
        self.root.join(name).exists()
    }

    fn ask(&mut self, op: u32, block: &mut [u8]) -> Result<usize, Error> {
        self.service.handle(op, block, 0)
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn block(size: usize) -> Vec<u8> {
    let mut block = vec![0; size];
    block[..4].copy_from_slice(MAGIC);
    block
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(bytes, at))
}

fn text_at(bytes: &[u8], at: usize) -> &str {
    let text = &bytes[at..];
    std::str::from_utf8(&text[..text.iter().position(|&b| b == 0).unwrap()]).unwrap()
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn fnv(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

#[test]
fn settings_merge_and_read_back() {
    let mut s = Setup::new();
    let mut b = block(0x1000);
    assert_eq!(s.ask(6, &mut b), Ok(8));
    for lines in ["loadOnStart=true\nspeed=12\nname=\"x\"\n", "speed=-3\nfast=false"] {
        let mut b = block(0x1000);
        put(&mut b, 4, lines.as_bytes());
        assert_eq!(s.service.handle(7, &mut b, lines.len()), Ok(0));
    }
    let mut b = block(0x1000);
    assert_eq!(s.ask(6, &mut b), Ok(8 + 3 * 8));
    let pairs: Vec<_> = (0..3).map(|i| (u32_at(&b, 8 + 8 * i), u32_at(&b, 12 + 8 * i) as i32)).collect();
    assert!(pairs.is_sorted());
    for (key, value) in [("loadOnStart", 1), ("speed", -3), ("fast", 0)] {
        assert!(pairs.contains(&(fnv(key), value)), "{key}");
    }
    assert_eq!(
        s.read("config/config.json"),
        "{\n  \"fast\": false,\n  \"loadOnStart\": true,\n  \"name\": \"x\",\n  \"speed\": -3\n}\n"
    );
    s.write("config/config.json", "{\"a\": 1,");
    assert_eq!(s.ask(6, &mut block(0x1000)), Err(Error::BAD_JSON));
}

#[test]
fn settings_that_crash_the_game_are_not_applied_twice() {
    let mut s = Setup::new();
    s.write("config/config.json", "{\"loadOnStart\": true}");
    assert_eq!(s.ask(9, &mut block(0x1000)), Ok(16));
    assert!(s.exists("config/config.applying"));
    assert_eq!(s.ask(9, &mut block(0x1000)), Err(Error::CRASHED));
    assert!(!s.exists("config/config.applying"));
    assert!(s.read("config/config.json").contains("false"));
}

#[test]
fn language_keeps_the_menus_name() {
    let mut s = Setup::new();
    assert_eq!(s.ask(5, &mut block(0x1000)), Err(Error::NOT_FOUND));
    s.write(
        "lang/language.json",
        "\u{feff}{\"Back\": \"Wr\\u00f3\\u0107 <x>\", \"_note\": \"skip\", \"Leonida Menu\": \"Menu\", \"Empty\": \"\", \"Back\": \"dup\"}",
    );
    let mut b = block(0x1000);
    let length = s.ask(5, &mut b).unwrap();
    assert_eq!((u32_at(&b, 0), u32_at(&b, 4) as usize), (1, length));
    assert_eq!((u32_at(&b, 8), text_at(&b, u32_at(&b, 12) as usize)), (fnv("Back"), "Wróć (x)"));
}

#[test]
fn garage_banks_are_separate_files() {
    let mut s = Setup::new();
    for bank in 1..=10u8 {
        let mut b = vec![bank; 0x27c0];
        let op = if bank == 1 { 4 } else { 32 + 2 * bank as u32 };
        assert_eq!(s.service.handle(op, &mut b, 0x27c0), Ok(0x27c0));
    }
    for bank in 1..=10u8 {
        let mut b = vec![0; 0x27c0];
        let op = if bank == 1 { 3 } else { 31 + 2 * bank as u32 };
        assert_eq!(s.service.handle(op, &mut b, 0), Ok(0x27c0));
        assert!(b.iter().all(|&byte| byte == bank));
    }
    assert!(s.exists("config/garage.cfg") && s.exists("config/garage_10.cfg"));
}

#[test]
fn favourites_are_checked() {
    let mut s = Setup::new();
    let mut b = block(0x1910);
    put(&mut b, 4, b"FAV1\x01");
    assert_eq!(s.service.handle(18, &mut b, 16), Err(Error::INVALID));
    assert_eq!(s.service.handle(18, &mut b, 48), Ok(48));
    assert_eq!(s.ask(17, &mut b), Ok(48));
}

#[test]
fn locations() {
    let mut s = Setup::new();
    s.write(
        "xml/teleports.xml",
        "<Teleports><!-- <Location name=\"no\" x=\"1\" y=\"1\" z=\"1\"/> -->\n  \
         <Location name=\"Pier &amp; Co\" author=\"me\" x=\"10.5\" y=\"-20\" z=\"5\" heading=\"90\"/>\n  \
         <Location x=\"1\" y=\"2\"/>\n  <Location x=\"20000\" y=\"2\" z=\"3\"/>\n</Teleports>\n",
    );
    const LIST: usize = 96;
    let mut b = block(16096);
    assert_eq!(s.ask(10, &mut b), Ok(LIST + 80));
    assert!(!s.exists("xml/teleports.xml") && s.exists("xml/teleports.xml.migrated"));
    assert_eq!([1, 2, 3].map(|i| u32_at(&b, 4 * i)), [1, 0, 1]);
    assert_eq!((text_at(&b, LIST + 16), text_at(&b, LIST + 48)), ("Pier & Co", "me"));
    assert_eq!((f32_at(&b, LIST), f32_at(&b, LIST + 4)), (10.5, -20.0));
    assert!((f32_at(&b, LIST + 12) - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    assert!(s.exists("xml/teleports/Pier _ Co_by_me.xml"));

    let mut add = |x: f32, author: &str| {
        let mut b = block(16096);
        for (i, value) in [x, 200.0, 30.0, std::f32::consts::FRAC_PI_2].into_iter().enumerate() {
            put(&mut b, 16 + 4 * i, &value.to_le_bytes());
        }
        put(&mut b, 16 + 48, author.as_bytes());
        (s.service.handle(11, &mut b, 0), b)
    };
    assert_eq!(add(50_000.0, "Ana").0, Err(Error::OUTSIDE));
    let (length, mut b) = add(100.0, "Ana");
    assert_eq!(length, Ok(LIST + 160));
    assert_eq!((text_at(&b, LIST + 16), text_at(&b, 64)), ("Location 1", "Ana"));
    assert!(s.exists("xml/teleports/Location 1_by_Ana.xml"));

    s.write("xml/teleports/broken.xml", "<Location x=\"1\" y=\"oops\" z=\"1\"/>");
    assert_eq!(s.ask(10, &mut b), Ok(LIST + 160));
    assert_eq!(u32_at(&b, 8), 1);
    let pier = b[LIST + 80..][..80].to_vec();
    put(&mut b, 16, &pier);
    assert_eq!(s.ask(12, &mut b), Ok(LIST + 80));
    assert!(!s.exists("xml/teleports/Pier _ Co_by_me.xml"));
    put(&mut b, 16, &pier);
    assert_eq!(s.ask(12, &mut b), Err(Error::GONE));
}

#[test]
fn deleting_one_of_several_locations_keeps_the_rest_of_the_file() {
    let mut s = Setup::new();
    s.write(
        "xml/teleports/two.xml",
        "<T>\n  <Location name=\"a\" x=\"1\" y=\"1\" z=\"1\"/>\n  <Location name=\"b\" x=\"2\" y=\"2\" z=\"2\"/>\n</T>\n",
    );
    let mut b = block(16096);
    s.ask(10, &mut b).unwrap();
    b.copy_within(96..176, 16);
    // The list holds radians, but a request to delete carries what the menu got.
    assert_eq!(s.ask(12, &mut b), Ok(176));
    assert_eq!(s.read("xml/teleports/two.xml"), "<T>\n  <Location name=\"b\" x=\"2\" y=\"2\" z=\"2\"/>\n</T>\n");
}

const RECORD: usize = 16;
const ITEMS: usize = 104;
const LIST: usize = 2152;
const SCENE: usize = 19752;

fn record_block(kind: u8) -> Vec<u8> {
    let mut b = block(if kind >= 4 { SCENE + 15136 } else { SCENE });
    b[RECORD + 0x53] = kind;
    b
}

/// Turns the first listed record into the next request.
fn pick(b: &mut [u8]) {
    b.copy_within(LIST..LIST + 88, RECORD);
}

#[test]
fn cars_outfits_and_favourites() {
    let mut s = Setup::new();
    s.write(
        "xml/garage/a.xml",
        "<?xml version=\"1.0\"?>\n<!-- <Vehicle model=\"1\"> -->\n<Vehicle version=\"1\" name=\"Komodo &amp; GT\" author='Ana' \
         model=\"0x1122334455667788\" neon=\"2\">\n  <Part hash=\"0x12345678\"/>\n  <Part hash=\"99\" />\n</Vehicle>\n",
    );
    s.write("xml/garage/bad.xml", "<Vehicle model=\"1\"><Part hash=\"0\"/></Vehicle>");
    s.write("xml/garage/open.xml", "<Vehicle model=\"1\">");
    let mut b = record_block(2);
    assert_eq!(s.ask(13, &mut b), Ok(LIST + 88));
    assert_eq!([1, 2, 3].map(|i| u32_at(&b, 4 * i)), [1, 2, 1]);
    assert_eq!((text_at(&b, LIST), text_at(&b, LIST + 32)), ("Komodo & GT", "Ana"));
    assert_eq!((b[LIST + 64], b[LIST + 80], b[LIST + 82], b[LIST + 83]), (0x88, 2, 2, 2));
    pick(&mut b);
    assert_eq!(s.ask(14, &mut b), Ok(ITEMS + 16));
    assert_eq!((u32_at(&b, ITEMS), u32_at(&b, ITEMS + 8)), (0x1234_5678, 99));

    let mut b = record_block(1);
    put(&mut b, RECORD + 32, b"Bo");
    put(&mut b, RECORD + 64, &0xAABB_CCDD_EEFF_0011u64.to_le_bytes());
    put(&mut b, RECORD + 72, &0x55u32.to_le_bytes());
    b[RECORD + 80] = 1;
    put(&mut b, ITEMS, &[0x0d, 0xf0, 0, 0, 7]);
    assert_eq!(s.ask(15, &mut b), Ok(LIST + 88));
    assert_eq!((text_at(&b, LIST), u32_at(&b, LIST + 72)), ("Outfit 1", 0x55));
    assert!(s.exists("xml/outfits/Outfit 1_by_Bo.xml"));
    pick(&mut b);
    assert_eq!(s.ask(15, &mut b), Ok(LIST + 88), "the same outfit is not written twice");
    pick(&mut b);
    assert_eq!(s.ask(16, &mut b), Ok(LIST));
    assert!(!s.exists("xml/outfits/Outfit 1_by_Bo.xml"));

    let mut b = record_block(3);
    put(&mut b, RECORD, b"Gang");
    b[RECORD + 80] = 1;
    put(&mut b, ITEMS, &0x3907_B800_D618_0FB1u64.to_le_bytes());
    assert_eq!(s.ask(15, &mut b), Ok(LIST + 88));
    assert!(s.read("xml/favorites/Gang_by_unknown.xml").contains("<Model hash=\"0x3907B800D6180FB1\"/>"));
}

#[test]
fn spooner_maps() {
    let mut s = Setup::new();
    s.write(
        "xml/spooner/maps/park.xml",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<SpoonerPlacements version=\"1\" name=\"Ramp park\" author=\"AlexZero\">\n\
         <ReferenceCoords><X>-1155.7462</X><Y>-127.0007</Y><Z>2.0410</Z></ReferenceCoords>\n\
         <Placement><ModelHash>0x54FB846B4B7D7821</ModelHash><Type>3</Type><HashName>Bike ramp</HashName>\n\
           <InitialHandle>2</InitialHandle><FrozenPos>true</FrozenPos><IsVisible>false</IsVisible><Scale>1.50</Scale>\n\
           <PositionRotation><X>-1150.2</X><Y>-130.0</Y><Z>1.1</Z><Pitch>0</Pitch><Roll>0</Roll><Yaw>90</Yaw></PositionRotation>\n\
           <Attachment isAttached=\"false\"/></Placement>\n\
         <Placement><ModelHash>0x81BDC927EE9C8D03</ModelHash><Type>2</Type><InitialHandle>1</InitialHandle>\n\
           <VehicleProperties neon=\"3\"><Part hash=\"0x12345678\"/><Part hash=\"7\"/></VehicleProperties>\n\
           <PositionRotation><X>1</X><Y>2</Y><Z>3</Z></PositionRotation><Attachment isAttached=\"false\"/></Placement>\n\
         <Placement><ModelHash>5</ModelHash><Type>3</Type><Dynamic>x</Dynamic>\n\
           <Attachment isAttached=\"true\"><AttachedTo>1</AttachedTo><CollisionWhileAttached>true</CollisionWhileAttached>\n\
             <X>-0.6</X><Y>1.2</Y><Z>1.2</Z><Pitch>20</Pitch><Roll>0</Roll><Yaw>45</Yaw></Attachment></Placement>\n\
         <Placement><ModelHash>6</ModelHash><Type>3</Type><PositionRotation><X>99999</X></PositionRotation></Placement>\n\
         <Placement><ModelHash>7</ModelHash><Type>3</Type><Attachment isAttached=\"true\"><AttachedTo>4</AttachedTo></Attachment></Placement>\n\
         </SpoonerPlacements>\n",
    );
    s.write("xml/spooner/maps/cdata.xml", "<SpoonerPlacements><![CDATA[x]]></SpoonerPlacements>");
    let mut b = record_block(4);
    assert_eq!(s.ask(13, &mut b), Ok(LIST + 88));
    assert_eq!((u32_at(&b, 4), u32_at(&b, 8), b[LIST + 80]), (1, 1, 3));
    pick(&mut b);
    assert_eq!(s.ask(14, &mut b), Ok(b.len()));
    let entry = |i: usize| SCENE + 32 + 96 * i;
    let parts = SCENE + 32 + 96 * 72;
    let check = |b: &[u8]| {
        assert_eq!((u32_at(b, SCENE), f32_at(b, SCENE + 16)), (3, -1155.7462));
        assert_eq!((text_at(b, entry(0) + 72), f32_at(b, entry(0) + 28)), ("Bike_ramp", 90.0));
        // scale; kind, flags, bone, neon, parent
        assert_eq!((b[entry(0) + 56], &b[entry(0) + 62..][..5]), (150, &[3, 5, 0, 0, 0xff][..]));
        assert_eq!((b[entry(1) + 60], &b[entry(1) + 62..][..5]), (2, &[2, 0, 0, 3, 0xff][..]));
        assert_eq!((b[entry(2) + 66], b[entry(2) + 63], f32_at(b, entry(2) + 44)), (1, 16, 20.0));
        assert_eq!((u32_at(b, parts), u32_at(b, parts + 4)), (0x1234_5678, 7));
    };
    check(&b);
    put(&mut b, RECORD, b"Copy\0");
    assert_eq!(s.ask(15, &mut b), Ok(LIST + 2 * 88));
    assert_eq!(text_at(&b, LIST), "Copy");
    pick(&mut b);
    b[SCENE..].fill(0);
    assert_eq!(s.ask(14, &mut b), Ok(b.len()));
    check(&b);
}

#[test]
fn spooner_builds() {
    let mut s = Setup::new();
    s.write(
        "xml/spooner/vehicles/t.xml",
        "<Vehicle name=\"Ramp truck\" author=\"A\"><ModelHash>0x81BDC927EE9C8D03</ModelHash><Type>2</Type>\
         <PlayerInvisible>true</PlayerInvisible><PlayerAlpha>40</PlayerAlpha>\
         <VehicleProperties neon=\"0\"><Part hash=\"0x1\"/></VehicleProperties><SpoonerAttachments>\
         <Attachment><ModelHash>9</ModelHash><Type>3</Type><Attachment isAttached=\"true\"><AttachedTo>VEHICLE</AttachedTo>\
         <Y>-1.5</Y></Attachment></Attachment><Attachment><ModelHash>10</ModelHash><Type>3</Type></Attachment>\
         </SpoonerAttachments></Vehicle>",
    );
    let mut b = record_block(5);
    assert_eq!(s.ask(13, &mut b), Ok(LIST + 88));
    assert_eq!((b[LIST + 80], b[LIST + 64]), (2, 0x03));
    pick(&mut b);
    assert_eq!(s.ask(14, &mut b), Ok(b.len()));
    let second = SCENE + 32 + 96;
    assert_eq!((u32_at(&b, SCENE + 4), u32_at(&b, SCENE + 12), b[second - 96 + 60]), (1, 40, 1));
    assert_eq!((b[second + 66], f32_at(&b, second + 36)), (0, -1.5));
    assert_eq!(s.ask(16, &mut b), Ok(LIST));
}

#[test]
fn bad_requests() {
    let mut s = Setup::new();
    assert_eq!(s.ask(99, &mut block(64)), Err(Error::INVALID));
    assert_eq!(s.ask(10, &mut [0; 16096]), Err(Error::INVALID));
    assert_eq!(s.ask(13, &mut record_block(9)), Err(Error::INVALID));
    assert_eq!(s.ask(13, &mut block(20)), Err(Error::INVALID));
}

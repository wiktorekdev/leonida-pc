//! The PS5 to Xbox address map in `data/`.

use std::collections::{HashMap, HashSet};

macro_rules! adapters {
    ($($variant:ident = $name:literal),* $(,)?) => {
        /// The port's functions the menu calls instead of a game function whose arguments differ.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Adapter { $($variant),* }

        impl Adapter {
            fn parse(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)* _ => None }
            }
        }
    };
}

adapters! {
    ApplyItem = "apply_item",
    AudioReference = "audio_reference",
    Banner = "banner",
    BuildImage = "build_image",
    Category = "category",
    Central = "central",
    CreateVehicle = "create_vehicle",
    DeleteTransaction = "delete_transaction",
    Draw = "draw",
    Enter = "enter",
    Filter = "filter",
    FirstComponent = "first_component",
    GrantItem = "grant_item",
    Help = "help",
    InventoryRequest = "inventory_request",
    ItemCount = "item_count",
    Label = "label",
    Leave = "leave",
    LookupTable = "lookup_table",
    Model = "model",
    Pair = "pair",
    Payment = "payment",
    Property = "property",
    RefreshFocus = "refresh_focus",
    Release = "release",
    RequestModel = "request_model",
    RequestSlot = "request_slot",
    SafeGroup = "safe_group",
    SetState = "set_state",
    SubmitObject = "submit_object",
    TextEntry = "text_entry",
    Ticker = "ticker",
    Transaction = "transaction",
    UseAction = "use_action",
    Wanted = "wanted",
}

/// What stands behind a PS5 address on PC. The numbers are Xbox RVAs unless noted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// `params` has one letter per parameter, `f` for floats. Zero: no counterpart is known.
    Function {
        rva: u32,
        params: &'static str,
    },
    /// The handler of a native. The menu calls these through its own invoker.
    Native(u32),
    Data(u32),
    Adapter(Adapter),
    /// Offset in the low block.
    Local(u32),
    Token,
}

pub struct Map {
    pub targets: HashMap<u64, Target>,
    /// Handler (as the menu passes it) to RVA.
    pub natives: HashMap<u64, u32>,
    /// Known starts of PS5 functions.
    pub functions: HashSet<u64>,
}

/// Unknown parameters: six in registers and four on the stack.
const ANY: &str = "iiiiiiiiii";

fn number(text: &str) -> u64 {
    let digits = text.trim_start_matches("0x").trim_start_matches("0X");
    u64::from_str_radix(digits, 16).unwrap_or_else(|_| panic!("address map: {text}"))
}

fn rows(text: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or_default().split_whitespace().collect::<Vec<_>>())
        .filter(|row| !row.is_empty())
}

impl Map {
    pub fn load() -> Self {
        use crate::addresses::low;
        let mut natives: HashMap<_, _> =
            rows(include_str!("../../data/natives.tsv")).map(|row| (number(row[1]), number(row[2]) as u32)).collect();
        let functions = rows(include_str!("../../data/ps5_functions.txt")).map(|row| number(row[0])).collect();
        let mut targets = HashMap::new();
        for row in rows(include_str!("../../data/addresses.tsv")) {
            let (address, kind) = (number(row[0]), row[1]);
            let value = || number(row[2]) as u32;
            let target = match kind {
                "fn" => Target::Function { rva: value(), params: row.get(3).copied().unwrap_or(ANY) },
                "native" => {
                    natives.insert(address, value());
                    Target::Native(value())
                }
                "data" => Target::Data(value()),
                "adapter" => Target::Adapter(Adapter::parse(row[2]).unwrap_or_else(|| panic!("no adapter {}", row[2]))),
                "pool" => Target::Local(low::POOLS + 8 * value()),
                "worlds" => Target::Local(low::WORLDS),
                "local" => Target::Local(value()),
                "hook" => Target::Local(low::HOOK_SLOTS + value()),
                "one" => Target::Local(low::ONE),
                "token" => Target::Token,
                _ => panic!("address map: kind {kind}"),
            };
            targets.insert(address, target);
        }
        Self { targets, natives, functions }
    }
}

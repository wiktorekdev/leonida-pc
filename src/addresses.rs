//! Every fixed address the port depends on, except the PS5 to Xbox map in `data/`.

/// The menu's own regions. The console loader puts them at these addresses and the menu's code relies on it.
pub const CONTROL_BASE: u64 = 0x92_0000_0000;
pub const CONTROL_SIZE: usize = 0x10_0000;
pub const MENU_BASE: u64 = 0x92_0040_0000;
/// Code the port adds. Close enough to the menu for a relative jump.
pub const CAVE_BASE: u64 = 0x92_0060_0000;
pub const CAVE_LIMIT: usize = 0x10_0000;

/// Pointers in the control region that cave code calls through.
pub const CAMERA_SLOT: u64 = CONTROL_BASE + 0xf_0000;
pub const AUTHOR_SLOT: u64 = CONTROL_BASE + 0xf_0008;
/// The page for the entry stubs of hooked menu functions.
pub const HOOK_STUBS: u64 = CONTROL_BASE + 0xf_1000;

/// The menu's own data in the control region.
pub mod control {
    /// The arena the menu allocates from.
    pub const ARENA: usize = 0x700;
    /// The boxes for requests to the helper.
    pub const MAILBOX: usize = 0x800;
    pub const MAILBOX_READY: usize = 0x83c;
    pub const SEAL_RECORD: usize = 0x180;
    /// What the menu draws in: a mark once it is there, the view, and the root of its objects.
    pub const DRAWING: usize = 0x1000;
    pub const DRAWING_MARK: u64 = u64::from_le_bytes(*b"GFXGFXFU");
    pub const VIEW: usize = 0x1008;
    pub const ROOT: usize = 0x1018;
    pub const SCRATCH: usize = 0x10a8;
}

/// The low block: call thunks and small variables. The menu calls the game through 32-bit immediates, so it has
/// to lie below 4 GiB.
pub mod low {
    pub const SIZE: usize = 0x4_0000;
    pub const ONE: u32 = 0x0;
    /// What the menu's watchdog reads as the game's callback slots.
    pub const HOOK_SLOTS: u32 = 0x100;
    pub const POOLS: u32 = 0x120;
    pub const CATALOG: u32 = 0x1a0;
    /// One bit per game function without an Xbox counterpart, set when the menu calls it.
    pub const MISSING: u32 = 0x200;
    pub const WORLDS: u32 = 0xa00;
    /// Text entry: 0 while typing, 1 accepted, 2 cancelled, 3 failed. The text follows as UTF-8.
    pub const ENTRY_STATUS: u32 = 0xb00;
    pub const ENTRY_TEXT: u32 = 0xb20;
    pub const THUNKS: u32 = 0x1000;
}

/// PS5 address ranges the menu may refer to.
pub mod ps5 {
    use std::ops::Range;
    pub const CODE: Range<u64> = 0x40_0000..0x936_92dc;
    pub const DATA: Range<u64> = 0x936_c000..0xebc_54f0;
    /// The menu passes a native's handler as its file address, and its invoker adds this.
    pub const NATIVE_BIAS: u32 = 0x40_0000;
    /// Game data without an Xbox counterpart reads as zero. The range is folded to keep that area small.
    pub const UNMAPPED_SIZE: usize = 0x100_0000;

    /// The player's waypoint marker. The menu reads it, but Xbox keeps it elsewhere, so the port fills it in.
    pub const WAYPOINT: u64 = 0xb39_2958;
    /// A lock in the zeroed area, which the title must not be handed.
    pub const MIRRORED_LOCK: u64 = 0xc31_8a20;
    /// The first of the lookup tables the menu passes as tokens, 48 bytes each.
    pub const TABLES: u64 = 0xe95_fb08;

    pub const fn unmapped_offset(address: u64) -> u32 {
        ((address - DATA.start) % UNMAPPED_SIZE as u64) as u32
    }
}

/// Offsets inside the menu image, v0.7.1.
pub mod menu {
    pub const TEXT_SIZE: usize = 0x10_ec1d;
    pub const RELRO: usize = 0x10_ec20;
    /// Read-only data. The menu hashes it while it runs, so it must stay as shipped.
    pub const SEALED: std::ops::Range<usize> = 0x12_cec0..0x19_3c80;
    pub const DATA: usize = 0x19_5000;
    pub const IMAGE_END: usize = 0x1b_7394;
    /// 256 pages of `{rows, count, 0, title}`, each row 64 bytes.
    pub const PAGES: usize = 0x11_2860;
    pub const SEAL: usize = 0x19_6b98;

    pub const ENTRY: u32 = 0x35f;
    pub const THREAD_CHECK: u32 = ENTRY + 0x22;
    pub const THREAD_CHECK_END: u32 = 0x3b4;

    /// Functions.
    pub const COMBO_HELP: u32 = 0xb_a25c;
    pub const LABEL: u32 = 0xb_a30a;
    pub const BUTTON_TEXT: u32 = 0xc_5f47;
    pub const COMBO_BUTTON: u32 = 0xd_6e23;
    pub const CAMERA_FILTER: u32 = 0xc_ea1a;
    pub const HUD_DRAW_CALL: u32 = 0x6_f391;
    pub const HUD_DRAW: u32 = 0x7_617b;
    /// Two calls of `NUMBER`, which writes a number, for "1/16" in the menu's header.
    pub const POSITION_CALL: u32 = 0xf_9e32;
    pub const COUNT_CALL: u32 = 0xf_9e78;
    pub const NUMBER: u32 = 0x8_a820;
    /// Shows a page with a row selected.
    pub const GO_TO: u32 = 0xf_01d0;
    pub const PAD_HOOK: u32 = 0x6_f414;
    pub const IMAGE_HOOK: u32 = 0x6_e29c;
    pub const ACQUIRE_HOOK: u32 = 0x6_f23f;

    /// Variables.
    pub const STATE_BLOCK: u32 = 0x19_6df0;
    pub const FIRST_ERROR: u32 = 0x19_6e2c;
    pub const PAD_ORIGINAL: u32 = 0x19_6f08;
    pub const IMAGE_ORIGINAL: u32 = 0x19_6ee0;
    pub const ACQUIRE_ORIGINAL: u32 = 0x19_6ee8;
    /// Movie acquisitions since the last pad poll.
    pub const STALL_COUNT: u32 = 0x19_6efc;
    pub const IMPORT_TIME: u32 = 0x19_6f10;
    pub const IMPORT_LOCAL_TIME: u32 = 0x19_6f18;
    pub const IMPORT_FILES: u32 = 0x19_6f20;
    pub const OPEN: u32 = 0x19_9b38;
    /// Why the world is not live, 0 in play.
    pub const NOT_LIVE: u32 = 0x19_9c60;
    pub const ROW: u32 = 0x19_a050;
    pub const PAGE: u32 = 0x19_a054;
    /// First row on screen.
    pub const SCROLL: u32 = 0x1b_252c;
    /// Counted up when the rows of the page have changed.
    pub const ROWS_CHANGED: u32 = 0x1b_2428;
    /// Rows a page can show.
    pub const VISIBLE_ROWS: u32 = 0x19_68d0;
    pub const COMBO_NOW: u32 = 0x19_f724;
    pub const COMBO_SAVED: u32 = 0x1a_7ac0;
    /// Five and seven pad masks that the combo indexes.
    pub const COMBO_MASKS: u32 = 0x16_904e;

    /// How the menu draws into the HUD movie.
    pub mod draw {
        /// Functions: set a property, get one, call a method, set a property to an object, make a text field.
        pub const SET: u32 = 0xf_929c;
        pub const GET: u32 = 0xf_59e2;
        pub const CALL: u32 = 0xf_4ee1;
        pub const SET_OBJECT: u32 = 0xf_5a48;
        pub const TEXT_FIELD: u32 = 0xf_f162;
        /// Places a text field, centred vertically.
        pub const PLACE_TEXT: u32 = 0x10_13ff;
        /// Text with a size and a colour, as the menu writes it.
        pub const FORMAT_TEXT: u32 = 0x10_1308;
        pub const FONT_SIZE: u32 = 0x10_13e9;
        pub const COLOR: u32 = 0xc_e857;
        pub const THEME: u32 = 0xb_7bdc;
        /// The operand of a call to the title's CreateObject.
        pub const CREATE_OBJECT: u32 = 0xf_f182;
        /// An empty value.
        pub const EMPTY: u32 = 0x12_f040;

        /// Measures in pixels of a 3840 x 2160 stage, as doubles.
        pub const WIDTH: u32 = 0x19_6828;
        pub const LEFT: u32 = 0x19_6830;
        pub const FIRST_ROW: u32 = 0x19_6848;
        pub const ROW_HEIGHT: u32 = 0x19_6858;
        pub const SCALE: u32 = 0x19_6820;
    }
}

/// RVAs in the Xbox title, 1.0.2.1.
pub mod title {
    pub const TIMESTAMP: u32 = 1_794_606_036;
    /// No other module in the process comes near this size.
    pub const MIN_IMAGE_SIZE: u32 = 0x900_0000;

    pub const LOCK: u32 = 0x4b40;
    pub const UNLOCK: u32 = 0x4d9_dab0;
    /// `call LOCK` in PLAYER_PED_ID. Scripts call it every frame, which gives the menu its script tick.
    pub const TICK_CALL: u32 = 0x450_449a;
    pub const ACQUIRE_SLOT: u32 = 0x656_8938;
    pub const ACQUIRE: u32 = 0x4e7_35d0;
    pub const IMAGE_SLOT: u32 = 0x656_8698;
    pub const IMAGE: u32 = 0x403_6e60;
    pub const SPECIAL_IMAGE: u32 = 0x403_7aa0;
    pub const RENDER_SIZE: u32 = 0x99f_ecf8;
    pub const HUD_OBJECT: u32 = 0x78a_ef28;
    pub const HUD_LIST: u32 = 0x999_aba0;
    pub const CAMERA_TABLE: u32 = 0x65b_6020;
    pub const CAMERA_UPDATE: u32 = 0x73_7b90;
    /// The table of all controls: count, then a pointer to 0x160-byte rows with the hash at +0x128.
    pub const CONTROLS: u32 = 0xab7_7bd4;

    /// Pointers to entity pools, in the order `addresses.tsv` numbers them.
    pub const POOLS: [u32; 8] =
        [0xabb_6918, 0xabb_e8c8, 0xabb_e2e8, 0x99a_af70, 0x7bc_6828, 0x9a6_31f0, 0x98f_84a0, 0xa02_ceb8];
    pub const WORLD_POOLS: u32 = 0xabb_e7c0;
    /// Count and pointer of the lookup tables the menu may ask for. `FIND_IN_TABLE` searches one of them.
    pub const TABLE_COUNT: u32 = 0xab5_66bc;
    pub const TABLES: u32 = 0xab5_66c0;
    pub const FIND_IN_TABLE: u32 = 0x3e2_4460;
    /// Its owner keeps the player's waypoint marker (_SET_NEW_WAYPOINT_AT_COORD 44EDDA0 -> 22E0350).
    pub const WAYPOINT_OWNER: u32 = 0x74f_c268;

    pub const GET_FRAME_COUNT: u32 = 0x3e8_5700;
    pub const DISABLE_CONTROL_ACTION: u32 = 0x4bc_94f0;
    pub const IS_USING_KEYBOARD_AND_MOUSE: u32 = 0x4bd_2520;
    pub const WANTED_QUERY: u32 = 0x3e8_81f0;
}

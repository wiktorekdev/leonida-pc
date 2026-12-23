//! Leonida PC: runs AlexZero's Leonida Menu, made for the PS5 version of GTA VI, in the Xbox version on PC.
//!
//! [`menu`] turns the console's file into code for this game, [`input`] reads pads and keys, [`saves`] keeps the
//! menu's files, and `runtime` puts it all into the running game.

pub mod addresses;
pub mod entry;
pub mod input;
pub mod menu;
#[cfg(windows)]
mod runtime;
pub mod saves;

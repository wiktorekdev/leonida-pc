//! The PS5 menu, from the console loader's file to an image and patches that run in the Xbox game.
//! Nothing here touches the running game, so all of it can be tested on any machine.

pub mod data;
pub mod image;
mod map;
pub mod package;
mod pages;
pub mod port;
mod thunks;

pub use map::Adapter;

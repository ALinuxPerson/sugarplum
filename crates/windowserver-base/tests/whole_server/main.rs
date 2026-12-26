//! Whole-server behavior, with clients and window pixels held in memory. The modules are named after what they test.

mod activation;
mod background;
#[path = "../support/client.rs"]
mod client;
mod display;
mod input;
mod key_focus;
mod menu_bar;
mod sessions;
mod stacking;
mod support;
mod windows;

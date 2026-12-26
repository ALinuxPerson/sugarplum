//! `TransactionCommitAsync`: the operations an app collected in a SkyLight transaction, and the packed list they are in.
//!
//! The format is from the disassembly of the server's stub and of the reader it hands the list to, in SkyLight 20G1443, and
//! agrees with the 84 samples of the first Big Sur recordings, the 6 of `goal27-mig-dock` and the 29 of
//! `goal27-mig-status-items`, which have only the operations of [`Operation`].

#![forbid(unsafe_code)]

pub mod operation_list;
mod requests;

pub use operation_list::*;
pub use requests::*;

#[cfg(test)]
mod tests;

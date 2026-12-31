// CAN bus analysis: logs, signal definitions, bus load and frame packing.
//
// Works on files only and has no UI dependency. Nothing here can send frames.
// See docs/adr/0002-can-workbench.md.

pub mod bits;
pub mod bus;
pub mod dbc;
pub mod log;
pub mod packing;
pub mod receive;

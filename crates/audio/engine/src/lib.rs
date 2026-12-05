//! Bridges two independent audio clocks: a local device (USB) and the network media clock.
//!
//! No I/O happens here, so the timing logic can be tested by simulation.

mod bridge;
mod controller;
mod resampler;
mod ring;
mod tap;

pub use bridge::{Config, DeviceToNet, NetToDevice};
pub use controller::RateController;
pub use resampler::Resampler;
pub use ring::MediaRing;
pub use tap::{Block, Tap, BLOCK};

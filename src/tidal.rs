//! Tidal mini parser and event generator, used as `Emitter`.

mod cycle;
mod parse;
mod step;

#[cfg(test)]
mod tests;

pub use cycle::{Cycle, Event, Span, SubCycle};
pub use step::{Constant, Target};

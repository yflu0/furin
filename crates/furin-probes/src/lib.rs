//! Probe and browser interfaces independent of the operating system and transport.

use furin_core::{Observation, ProbeError};
use std::{future::Future, pin::Pin};

pub type Sample<'a> = Pin<Box<dyn Future<Output = Result<Observation, ProbeError>> + Send + 'a>>;

/// A configured, read-only observation of one target.
pub trait Probe: Send + Sync {
    fn sample(&self) -> Sample<'_>;
}

/// Read text in a browser target selected when the driver is constructed.
pub trait BrowserDriver: Send + Sync {
    fn query_text<'a>(&'a self, selector: &'a str) -> Sample<'a>;
}

use crate::Power;
use anyhow::Result;
#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use anyhow::ensure;
    use core_foundation::{
        base::TCFType,
        string::{CFString, CFStringRef},
    };
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            kind: CFStringRef,
            level: u32,
            name: CFStringRef,
            id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }
    #[derive(Default)]
    pub struct Assertions {
        system: Option<Guard>,
        display: Option<Guard>,
    }
    struct Guard(u32);
    impl Guard {
        fn new(kind: &str) -> Result<Self> {
            let mut id = 0;
            let kind = CFString::new(kind);
            let name = CFString::new("Furin active watches");
            ensure!(
                unsafe {
                    IOPMAssertionCreateWithName(
                        kind.as_concrete_TypeRef(),
                        255,
                        name.as_concrete_TypeRef(),
                        &mut id,
                    )
                } == 0,
                "power assertion unavailable"
            );
            Ok(Self(id))
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe { IOPMAssertionRelease(self.0) };
        }
    }
    impl Assertions {
        pub fn set(&mut self, policy: Power) -> Result<()> {
            for (slot, needed, name) in [
                (
                    &mut self.system,
                    policy >= Power::System,
                    "PreventUserIdleSystemSleep",
                ),
                (
                    &mut self.display,
                    policy == Power::Display,
                    "PreventUserIdleDisplaySleep",
                ),
            ] {
                if needed && slot.is_none() {
                    *slot = Some(Guard::new(name)?);
                } else if !needed {
                    slot.take();
                }
            }
            Ok(())
        }
    }
}
#[cfg(target_os = "macos")]
pub use platform::Assertions;
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub struct Assertions;
#[cfg(not(target_os = "macos"))]
impl Assertions {
    pub fn set(&mut self, p: Power) -> Result<()> {
        anyhow::ensure!(p == Power::None, "power assertions require macOS");
        Ok(())
    }
}

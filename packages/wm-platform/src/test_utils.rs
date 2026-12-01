//! Utilities for testing.
//!
//! Available via the `test_utils` Cargo feature.
use std::sync::{atomic::AtomicBool, Arc};

#[cfg(target_os = "macos")]
pub use crate::WindowId;
pub use crate::{Dispatcher, Display, NativeWindow};

impl Dispatcher {
  /// Creates a mock `Dispatcher` for use in tests.
  ///
  /// Native operations on the mock are unsupported.
  #[must_use]
  pub fn mock() -> Self {
    Self::new(None, Arc::new(AtomicBool::new(false)))
  }
}

impl NativeWindow {
  /// Creates a mock `NativeWindow` for use in tests.
  ///
  /// Only identity, cloning, and comparison are available on the mock.
  #[must_use]
  pub fn mock() -> Self {
    Self {
      inner: crate::native_handle::NativeHandle::mock(),
    }
  }
}

impl Display {
  /// Creates a mock `Display` for use in tests.
  ///
  /// Native operations on the mock panic.
  #[must_use]
  pub fn mock() -> Self {
    Self {
      inner: crate::native_handle::NativeHandle::mock(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn mock_windows_have_safe_unique_identity() {
    let first = NativeWindow::mock();
    let second = NativeWindow::mock();
    assert_eq!(first, first.clone());
    assert_ne!(first, second);
    assert_ne!(first.id(), second.id());
  }
}

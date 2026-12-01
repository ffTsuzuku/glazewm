#[cfg(not(feature = "test_utils"))]
pub(crate) type NativeHandle<T> = T;

#[cfg(feature = "test_utils")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NativeHandle<T> {
  Real(T),
  Mock(usize),
}

#[cfg(feature = "test_utils")]
impl<T> NativeHandle<T> {
  /// Creates a unique inert handle without constructing native objects.
  pub(crate) fn mock() -> Self {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
    Self::Mock(NEXT_ID.fetch_add(1, Ordering::Relaxed))
  }
}

#[cfg(feature = "test_utils")]
impl<T> From<T> for NativeHandle<T> {
  fn from(value: T) -> Self {
    Self::Real(value)
  }
}

#[cfg(feature = "test_utils")]
impl<T> std::ops::Deref for NativeHandle<T> {
  type Target = T;

  fn deref(&self) -> &Self::Target {
    match self {
      Self::Real(value) => value,
      Self::Mock(_) => {
        panic!("Native operations are unavailable on mock handles.")
      }
    }
  }
}

use wm_platform::LengthValue;

use super::set_window_size;
use crate::{
  models::WindowContainer,
  traits::{CommonGetters, PositionGetters, TilingSizeGetters},
  wm_state::WmState,
};

/// Resizes the tiled allocation or floating rectangle by the requested
/// deltas.
pub fn resize_window(
  window: &WindowContainer,
  width_delta: Option<LengthValue>,
  height_delta: Option<LengthValue>,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let width = target_length(window, width_delta, true)?;
  let height = target_length(window, height_delta, false)?;
  set_window_size(window.clone(), width, height, state)
}

/// Converts a delta using the allocation that will actually be resized.
fn target_length(
  window: &WindowContainer,
  delta: Option<LengthValue>,
  is_width: bool,
) -> anyhow::Result<Option<LengthValue>> {
  let Some(delta) = delta else {
    return Ok(None);
  };
  let (rect, available) = if let Ok(window) = window.as_tiling_container()
  {
    let Some(allocation) = window.container_to_resize(is_width)? else {
      return Ok(None);
    };
    (
      allocation.to_rect()?,
      allocation.resize_available_length(is_width)?,
    )
  } else {
    let Some(parent) = window.parent() else {
      return Ok(None);
    };
    let parent_rect = parent.to_rect()?;
    (
      window.to_rect()?,
      if is_width {
        parent_rect.width()
      } else {
        parent_rect.height()
      },
    )
  };
  let current = if is_width {
    rect.width()
  } else {
    rect.height()
  };
  Ok(Some(LengthValue::from_px(
    current + delta.to_px(available, None),
  )))
}

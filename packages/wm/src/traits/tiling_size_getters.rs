use std::cell::Ref;

use ambassador::delegatable_trait;
use anyhow::Context;
use wm_common::{ContainerLayout, GapsConfig, TilingDirection};

use super::{CommonGetters, PositionGetters, TilingDirectionGetters};
use crate::models::TilingContainer;

pub const MIN_TILING_SIZE: f32 = 0.01;

#[delegatable_trait]
pub trait TilingSizeGetters: CommonGetters {
  fn tiling_size(&self) -> f32;

  fn set_tiling_size(&self, tiling_size: f32);

  fn gaps_config(&self) -> Ref<'_, GapsConfig>;

  fn set_gaps_config(&self, gaps_config: GapsConfig);

  /// Gets the horizontal and vertical gaps between windows in pixels.
  fn inner_gaps(&self) -> anyhow::Result<(i32, i32)> {
    let monitor = self.monitor().context("No monitor.")?;
    let monitor_rect = monitor.native_properties().bounds;
    let gaps_config = self.gaps_config();

    let scale_factor = if gaps_config.scale_with_dpi {
      monitor.native_properties().scale_factor
    } else {
      1.
    };

    Ok((
      gaps_config
        .inner_gap
        .to_px(monitor_rect.height(), Some(scale_factor)),
      gaps_config
        .inner_gap
        .to_px(monitor_rect.width(), Some(scale_factor)),
    ))
  }

  /// Gets the container to resize when resizing a tiling window.
  fn container_to_resize(
    &self,
    is_width_resize: bool,
  ) -> anyhow::Result<Option<TilingContainer>> {
    let direction = if is_width_resize {
      TilingDirection::Horizontal
    } else {
      TilingDirection::Vertical
    };
    let mut child = self.as_container();
    while let Some(parent) = child.parent() {
      let Ok(parent) = parent.as_direction_container() else {
        break;
      };
      if parent.layout() == ContainerLayout::Tiles
        && parent.tiling_direction() == direction
        && parent.tiling_children().count() > 1
      {
        return Ok(Some(child.as_tiling_container()?));
      }
      child = parent.as_container();
    }
    Ok(None)
  }

  /// Available length shared by this allocation and its tiled siblings.
  fn resize_available_length(
    &self,
    is_width_resize: bool,
  ) -> anyhow::Result<i32> {
    let parent = self.parent().context("No parent.")?;
    let rect = parent.to_rect()?;
    let (horizontal_gap, vertical_gap) = self.inner_gaps()?;
    let count = i32::try_from(self.tiling_siblings().count())?;
    Ok(
      if is_width_resize {
        rect.width() - horizontal_gap * count
      } else {
        rect.height() - vertical_gap * count
      }
      .max(1),
    )
  }
}

/// Implements the `TilingSizeGetters` trait for a given struct.
///
/// Expects that the struct has a wrapping `RefCell` containing a struct
/// with a `tiling_size` field.
#[macro_export]
macro_rules! impl_tiling_size_getters {
  ($struct_name:ident) => {
    impl TilingSizeGetters for $struct_name {
      fn tiling_size(&self) -> f32 {
        self.0.borrow().tiling_size
      }

      fn set_tiling_size(&self, tiling_size: f32) {
        self.0.borrow_mut().tiling_size = tiling_size;
      }

      fn gaps_config(&self) -> Ref<'_, GapsConfig> {
        Ref::map(self.0.borrow(), |inner| &inner.gaps_config)
      }

      fn set_gaps_config(&self, gaps_config: GapsConfig) {
        self.0.borrow_mut().gaps_config = gaps_config;
      }
    }
  };
}

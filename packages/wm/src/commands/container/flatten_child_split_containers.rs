use wm_common::ContainerLayout;

use super::flatten_split_container;
use crate::{
  models::Container,
  traits::{CommonGetters, TilingDirectionGetters, TilingSizeGetters},
};

/// Removes redundant splits while preserving nested layout boundaries.
pub fn flatten_child_split_containers(
  parent: &Container,
) -> anyhow::Result<()> {
  let Ok(parent) = parent.as_direction_container() else {
    return Ok(());
  };

  loop {
    let mut changed = false;
    let children = parent.children();
    for child in children.iter().filter_map(Container::as_split) {
      flatten_child_split_containers(&child.clone().into())?;
      let is_empty = child.child_count() == 0;
      let tiled = parent.layout() == ContainerLayout::Tiles
        && child.layout() == ContainerLayout::Tiles;
      let only_child = parent.tiling_children().count() == 1;
      if child.child_count() <= 1
        || (tiled
          && (only_child
            || child.tiling_direction() == parent.tiling_direction()))
      {
        if tiled && only_child && child.child_count() > 1 {
          parent.set_tiling_direction(child.tiling_direction());
        }
        flatten_split_container(child.clone())?;
        if is_empty {
          let total: f32 = parent
            .tiling_children()
            .map(|child| child.tiling_size())
            .sum();
          for sibling in parent.tiling_children() {
            sibling.set_tiling_size(sibling.tiling_size() / total);
          }
        }
        changed = true;
      }
    }
    if !changed {
      break;
    }
  }

  Ok(())
}

#[cfg(test)]
mod tests {
  use wm_common::{ContainerLayout, TilingDirection};

  use super::*;
  use crate::models::{SplitContainer, TilingWindow, Workspace};

  #[test]
  fn preserves_accordion_beside_tiles_and_after_last_tile_closes() {
    let a = TilingWindow::mock().call();
    let b = TilingWindow::mock().call();
    let c = TilingWindow::mock().call();
    let group = SplitContainer::mock()
      .layout(ContainerLayout::Accordion)
      .tiling_containers(vec![a.into(), b.into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![group.clone().into(), c.clone().into()])
      .call();

    flatten_child_split_containers(&workspace.clone().into()).unwrap();
    assert_eq!(workspace.children()[0].id(), group.id());

    super::super::detach_container(c.into()).unwrap();
    flatten_child_split_containers(&workspace.clone().into()).unwrap();
    assert_eq!(workspace.children()[0].id(), group.id());
    assert_eq!(workspace.layout(), ContainerLayout::Tiles);
    assert_eq!(group.layout(), ContainerLayout::Accordion);
  }

  #[test]
  fn preserves_nested_accordion_boundaries() {
    let group = SplitContainer::mock()
      .layout(ContainerLayout::Accordion)
      .tiling_containers(vec![
        TilingWindow::mock().call().into(),
        TilingWindow::mock().call().into(),
      ])
      .call();
    let workspace = Workspace::mock()
      .layout(ContainerLayout::Accordion)
      .tiling_containers(vec![
        group.clone().into(),
        TilingWindow::mock().call().into(),
      ])
      .call();

    flatten_child_split_containers(&workspace.clone().into()).unwrap();
    assert_eq!(workspace.children()[0].id(), group.id());
  }

  #[test]
  fn adopts_actual_direction_of_sole_tiled_split() {
    let group = SplitContainer::mock()
      .tiling_containers(vec![
        TilingWindow::mock().call().into(),
        TilingWindow::mock().call().into(),
      ])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![group.into()])
      .call();

    flatten_child_split_containers(&workspace.clone().into()).unwrap();
    assert_eq!(workspace.child_count(), 2);
    assert_eq!(workspace.tiling_direction(), TilingDirection::Horizontal);
  }
}

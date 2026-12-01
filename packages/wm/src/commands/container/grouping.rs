use std::collections::HashMap;

use anyhow::{bail, Context};
use uuid::Uuid;
use wm_common::{ContainerLayout, TilingDirection, WmEvent};
use wm_platform::Direction;

use super::{
  attach_container, detach_container, flatten_child_split_containers,
  flatten_split_container, set_focused_descendant,
  wrap_in_split_container,
};
use crate::{
  models::{
    Container, SplitContainer, TilingContainer, TilingWindow, Workspace,
  },
  traits::{CommonGetters, TilingDirectionGetters, TilingSizeGetters},
  user_config::UserConfig,
  wm_state::WmState,
};

pub enum UngroupTarget {
  Direction(Direction),
  All,
}

/// Finds the nearest explicit accordion group, excluding workspace layout.
pub fn accordion_group(container: &Container) -> Option<SplitContainer> {
  container.ancestors().find_map(|ancestor| {
    ancestor
      .as_split()
      .filter(|split| split.layout() == ContainerLayout::Accordion)
      .cloned()
  })
}

/// Finds an insertion slot beside the outermost explicit group containing
/// a window.
pub fn tiling_insertion_target(
  sibling: &Container,
) -> Option<(Container, usize)> {
  let anchor = sibling
    .ancestors()
    .filter(|ancestor| {
      ancestor
        .as_split()
        .is_some_and(|split| split.layout() == ContainerLayout::Accordion)
    })
    .last()
    .unwrap_or_else(|| sibling.clone());
  Some((anchor.parent()?, anchor.index() + 1))
}

/// Groups two live tiling windows while retaining the currently focused
/// leaf.
pub fn group_window(
  source: &TilingWindow,
  target: TilingWindow,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let workspace = validate_window(source, state)?;
  let target_workspace = validate_window(&target, state)?;
  if source.id() == target.id() {
    bail!("Cannot group a window with itself.");
  }
  if workspace.id() != target_workspace.id() {
    bail!("Grouped windows must be on the same workspace.");
  }

  let target_group = accordion_group(&target.clone().into());
  if target_group.as_ref().is_some_and(|group| {
    accordion_group(&source.clone().into())
      .is_some_and(|source_group| source_group.id() == group.id())
  }) {
    return Ok(());
  }

  let source_parent = source.parent().context("Source has no parent.")?;
  let target_parent = target.parent().context("Target has no parent.")?;
  let focused = state.focused_container();
  let recency = workspace
    .descendant_focus_order()
    .map(|leaf| leaf.id())
    .collect();

  if let Some(group) = target_group {
    detach_container(source.clone().into())?;
    attach_container(&source.clone().into(), &group.into(), None)?;
  } else {
    let parent = target_parent.as_direction_container()?;
    let group = SplitContainer::with_layout(
      parent.tiling_direction(),
      ContainerLayout::Accordion,
      config.value.gaps.clone(),
    );
    if source_parent == target_parent {
      let mut members = [source.clone(), target];
      members.sort_by_key(CommonGetters::index);
      wrap_in_split_container(
        &group,
        &target_parent,
        &members.into_iter().map(Into::into).collect::<Vec<_>>(),
      )?;
    } else {
      wrap_in_split_container(&group, &target_parent, &[target.into()])?;
      detach_container(source.clone().into())?;
      attach_container(&source.clone().into(), &group.into(), None)?;
    }
  }

  finish_edit(workspace, focused, recency, state)
}

/// Extracts one leaf from its nearest group or dissolves that group.
pub fn ungroup_window(
  source: &TilingWindow,
  target: UngroupTarget,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let workspace = validate_window(source, state)?;
  let Some(group) = accordion_group(&source.clone().into()) else {
    return Ok(());
  };
  let parent = group.parent().context("Group has no parent.")?;
  let parent_direction = parent.as_direction_container()?;
  let focused = state.focused_container();
  let recency = workspace
    .descendant_focus_order()
    .map(|leaf| leaf.id())
    .collect();

  match target {
    UngroupTarget::All => {
      if parent_direction.layout() == ContainerLayout::Accordion {
        wrap_group(
          &group,
          &parent,
          parent_direction.tiling_direction(),
          config,
        )?;
      }
      flatten_split_container(group)?;
    }
    UngroupTarget::Direction(direction) => {
      let source_parent =
        source.parent().context("Source has no parent.")?;
      let path = source
        .self_and_ancestors()
        .take_while(|ancestor| ancestor.id() != group.id())
        .map(|ancestor| ancestor.as_tiling_container())
        .collect::<anyhow::Result<Vec<_>>>()?;
      let share = path
        .iter()
        .map(TilingSizeGetters::tiling_size)
        .product::<f32>();
      let axis = TilingDirection::from_direction(&direction);
      let destination = if parent_direction.layout()
        != ContainerLayout::Tiles
        || parent_direction.tiling_direction() != axis
      {
        wrap_group(&group, &parent, axis, config)?.into()
      } else {
        parent
      };
      let outer_size = group.tiling_size();
      remove_leaf(source, &source_parent, &path, &group);
      let index = group.index()
        + usize::from(matches!(
          direction,
          Direction::Right | Direction::Down
        ));
      destination
        .borrow_children_mut()
        .insert(index, source.clone().into());
      destination
        .borrow_child_focus_order_mut()
        .push_back(source.id());
      *source.borrow_parent_mut() = Some(destination);
      source.set_tiling_size(outer_size * share);
      group.set_tiling_size(outer_size * (1.0 - share));
    }
  }

  finish_edit(workspace, focused, recency, state)
}

/// Checks command subjects before changing any links.
fn validate_window(
  window: &TilingWindow,
  state: &WmState,
) -> anyhow::Result<Workspace> {
  if state.container_by_id(window.id()).is_none() || window.is_detached() {
    bail!("Grouping requires a live tiling window.");
  }
  window.workspace().context("Window has no workspace.")
}

/// Introduces a tiled allocation around a group without changing its
/// region.
fn wrap_group(
  group: &SplitContainer,
  parent: &Container,
  direction: TilingDirection,
  config: &UserConfig,
) -> anyhow::Result<SplitContainer> {
  let wrapper = SplitContainer::new(direction, config.value.gaps.clone());
  wrap_in_split_container(&wrapper, parent, &[group.clone().into()])?;
  Ok(wrapper)
}

/// Unlinks a leaf without normalizing ancestors during the larger edit.
fn remove_leaf(
  source: &TilingWindow,
  parent: &Container,
  path: &[TilingContainer],
  group: &SplitContainer,
) {
  parent
    .borrow_children_mut()
    .retain(|child| child.id() != source.id());
  parent
    .borrow_child_focus_order_mut()
    .retain(|id| *id != source.id());
  *source.borrow_parent_mut() = None;
  let mut removed_share = source.tiling_size();
  for ancestor in path.iter().skip(1) {
    let original_size = ancestor.tiling_size();
    normalize_sizes(&ancestor.as_container());
    ancestor.set_tiling_size(original_size * (1.0 - removed_share));
    removed_share *= original_size;
  }
  normalize_sizes(&group.clone().into());
}

/// Restores normalized shares after removing part of an allocation.
fn normalize_sizes(parent: &Container) {
  let remaining: f32 = parent
    .tiling_children()
    .map(|child| child.tiling_size())
    .sum();
  for sibling in parent.tiling_children() {
    if remaining > 0.0 {
      sibling.set_tiling_size(sibling.tiling_size() / remaining);
    }
  }
}

/// Normalizes a completed edit and schedules one redraw and stacking
/// update.
fn finish_edit(
  workspace: Workspace,
  focused: Option<Container>,
  recency: Vec<Uuid>,
  state: &mut WmState,
) -> anyhow::Result<()> {
  flatten_child_split_containers(&workspace.clone().into())?;
  let ranks = recency
    .into_iter()
    .enumerate()
    .map(|(rank, id)| (id, rank))
    .collect::<HashMap<_, _>>();
  for parent in workspace.self_and_descendants() {
    let mut children = parent.children();
    children.make_contiguous().sort_by_key(|child| {
      child
        .self_and_descendants()
        .filter_map(|descendant| ranks.get(&descendant.id()).copied())
        .min()
    });
    *parent.borrow_child_focus_order_mut() =
      children.iter().map(CommonGetters::id).collect();
  }
  if let Some(focused) = focused.filter(|focused| !focused.is_detached()) {
    set_focused_descendant(&focused, None);
    state.emit_event(WmEvent::FocusedContainerMoved {
      focused_container: focused.to_dto()?,
    });
  }
  state
    .pending_sync
    .queue_container_to_redraw(workspace.clone())
    .queue_workspace_to_reorder(workspace);
  Ok(())
}

#[cfg(test)]
#[path = "grouping_tests.rs"]
mod tests;

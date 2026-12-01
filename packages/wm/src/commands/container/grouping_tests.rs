use std::{collections::HashSet, mem::ManuallyDrop};

use clap::Parser;
use wm_common::{ContainerLayout, InvokeCommand, TilingDirection};

use super::*;
use crate::{
  commands::container::{attach_container, set_focused_descendant},
  models::{Monitor, TilingContainer},
  traits::PositionGetters,
  wm::WindowManager,
};

/// Attaches a complete test tree without invoking native shutdown on drop.
fn manager(workspace: &Workspace) -> (ManuallyDrop<WmState>, UserConfig) {
  let state = WmState::mock();
  let monitor = Monitor::mock().workspaces(vec![workspace.clone()]).call();
  attach_container(
    &monitor.into(),
    &state.root_container.clone().into(),
    None,
  )
  .unwrap();
  (ManuallyDrop::new(state), UserConfig::mock())
}

/// Runs the same parsed command and dispatcher used by keybindings and
/// IPC.
fn run(
  state: &mut WmState,
  config: &mut UserConfig,
  source: impl Into<Container>,
  command: &str,
) -> anyhow::Result<()> {
  let parsed = InvokeCommand::try_parse_from(
    std::iter::once("").chain(command.split_whitespace()),
  )?;
  WindowManager::run_command(&parsed, source.into(), state, config)
}

/// Checks the observable tree invariants after a complete command.
fn assert_tree(workspace: &Workspace) {
  let mut ids = HashSet::new();
  for node in workspace.self_and_descendants() {
    assert!(ids.insert(node.id()), "Duplicate container.");
    let children = node.children();
    let child_ids = children
      .iter()
      .map(CommonGetters::id)
      .collect::<HashSet<_>>();
    let focus_ids = node
      .borrow_child_focus_order()
      .iter()
      .copied()
      .collect::<HashSet<_>>();
    assert_eq!(child_ids, focus_ids);
    assert_eq!(children.len(), node.borrow_child_focus_order().len());
    for child in &children {
      assert_eq!(child.parent(), Some(node.clone()));
    }
    let tiling_children = node.tiling_children().collect::<Vec<_>>();
    if !tiling_children.is_empty() {
      let total: f32 = tiling_children
        .iter()
        .map(TilingSizeGetters::tiling_size)
        .sum();
      assert!((total - 1.0).abs() < 0.0001, "Invalid size sum {total}.");
      assert!(tiling_children
        .iter()
        .all(|child| child.tiling_size().is_finite()
          && child.tiling_size() > 0.0));
    }
  }
  workspace.to_dto().unwrap();
}

/// Constructs an accordion split using the ordinary model builders.
fn group(children: Vec<TilingContainer>) -> SplitContainer {
  SplitContainer::mock()
    .layout(ContainerLayout::Accordion)
    .tiling_containers(children)
    .call()
}

#[test]
fn groups_nonadjacent_windows_without_stealing_focus() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let workspace = Workspace::mock()
    .tiling_containers(vec![
      a.clone().into(),
      b.clone().into(),
      c.clone().into(),
    ])
    .call();
  let (mut state, mut config) = manager(&workspace);
  set_focused_descendant(&b.clone().into(), None);
  let outer_before = b.tiling_size();

  run(
    &mut state,
    &mut config,
    a.clone(),
    &format!("group --with {}", c.id()),
  )
  .unwrap();
  let grouped = accordion_group(&a.clone().into()).unwrap();
  assert_eq!(
    grouped
      .children()
      .iter()
      .map(CommonGetters::id)
      .collect::<Vec<_>>(),
    vec![a.id(), c.id()]
  );
  assert!((b.tiling_size() - outer_before).abs() < 0.0001);
  assert_eq!(state.focused_container().unwrap().id(), b.id());
  let group_rect = grouped.to_rect().unwrap();
  let b_rect = b.to_rect().unwrap();
  let a_rect = a.to_rect().unwrap();
  let c_rect = c.to_rect().unwrap();
  assert!(group_rect.x() + group_rect.width() <= b_rect.x());
  assert!(
    a_rect.x() < c_rect.x() + c_rect.width()
      && c_rect.x() < a_rect.x() + a_rect.width()
  );
  assert!(
    a_rect.x() >= group_rect.x()
      && c_rect.x() + c_rect.width()
        <= group_rect.x() + group_rect.width()
  );
  let snapshot =
    serde_json::to_value(workspace.to_dto().unwrap()).unwrap();
  run(
    &mut state,
    &mut config,
    a.clone(),
    &format!("group --with {}", c.id()),
  )
  .unwrap();
  assert_eq!(
    snapshot,
    serde_json::to_value(workspace.to_dto().unwrap()).unwrap()
  );
  assert!(!state.pending_sync.containers_to_redraw().is_empty());
  assert!(!state.pending_sync.workspaces_to_reorder().is_empty());
  assert_tree(&workspace);
}

#[test]
fn groups_across_parent_relationships_and_joins_existing_group() {
  for source_nested in [false, true] {
    let a = TilingWindow::mock().call();
    let b = TilingWindow::mock().call();
    let c = TilingWindow::mock().call();
    let d = TilingWindow::mock().call();
    let nested = SplitContainer::mock()
      .tiling_direction(TilingDirection::Vertical)
      .tiling_containers(vec![b.clone().into(), c.clone().into()])
      .call();
    let workspace = Workspace::mock()
      .tiling_containers(vec![
        a.clone().into(),
        nested.into(),
        d.clone().into(),
      ])
      .call();
    let (mut state, mut config) = manager(&workspace);
    let (source, target) = if source_nested {
      (b.clone(), a.clone())
    } else {
      (a.clone(), b.clone())
    };
    run(
      &mut state,
      &mut config,
      source.clone(),
      &format!("group --with {}", target.id()),
    )
    .unwrap();
    let grouped = accordion_group(&source.clone().into()).unwrap();
    assert_eq!(
      accordion_group(&target.clone().into()).unwrap().id(),
      grouped.id()
    );
    run(
      &mut state,
      &mut config,
      d.clone(),
      &format!("group --with {}", target.id()),
    )
    .unwrap();
    assert_eq!(accordion_group(&d.into()).unwrap().id(), grouped.id());
    assert_eq!(grouped.child_count(), 3);
    assert_tree(&workspace);
  }
}

#[test]
fn invalid_grouping_leaves_layout_unchanged() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let floating = crate::models::NonTilingWindow::mock().call();
  let workspace = Workspace::mock()
    .tiling_containers(vec![a.clone().into()])
    .non_tiling_windows(vec![floating.clone()])
    .call();
  let other = Workspace::mock()
    .name("2".into())
    .tiling_containers(vec![b.clone().into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  let monitor = workspace.monitor().unwrap();
  attach_container(&other.into(), &monitor.into(), None).unwrap();
  let before = serde_json::to_value(workspace.to_dto().unwrap()).unwrap();
  for target in [a.id(), b.id(), floating.id(), uuid::Uuid::new_v4()] {
    assert!(run(
      &mut state,
      &mut config,
      a.clone(),
      &format!("group --with {target}")
    )
    .is_err());
    assert_eq!(
      before,
      serde_json::to_value(workspace.to_dto().unwrap()).unwrap()
    );
  }
  assert!(run(
    &mut state,
    &mut config,
    floating,
    "group --direction right"
  )
  .is_err());
  assert!(group_window(
    &TilingWindow::mock().call(),
    a.clone(),
    &mut state,
    &config
  )
  .is_err());
  assert!(
    run(&mut state, &mut config, a, "group --direction right").is_err()
  );
  assert_tree(&workspace);
}

#[test]
fn extracts_each_direction_and_dissolves_remaining_group() {
  for direction in ["left", "right", "up", "down"] {
    let a = TilingWindow::mock().call();
    let b = TilingWindow::mock().call();
    let c = TilingWindow::mock().call();
    let d = TilingWindow::mock().call();
    let grouped =
      group(vec![a.clone().into(), b.clone().into(), c.clone().into()]);
    let workspace = Workspace::mock()
      .tiling_containers(vec![grouped.clone().into(), d.clone().into()])
      .call();
    let (mut state, mut config) = manager(&workspace);
    set_focused_descendant(&a.clone().into(), None);
    let d_size = d.tiling_size();
    run(
      &mut state,
      &mut config,
      a.clone(),
      &format!("ungroup --direction {direction}"),
    )
    .unwrap();
    let a_rect = a.to_rect().unwrap();
    let group_rect = grouped.to_rect().unwrap();
    match direction {
      "left" => assert!(a_rect.x() + a_rect.width() <= group_rect.x()),
      "right" => {
        assert!(group_rect.x() + group_rect.width() <= a_rect.x());
      }
      "up" => assert!(a_rect.y() + a_rect.height() <= group_rect.y()),
      _ => assert!(group_rect.y() + group_rect.height() <= a_rect.y()),
    }
    assert!((d.tiling_size() - d_size).abs() < 0.0001);
    assert_eq!(state.focused_container().unwrap().id(), a.id());
    assert!(accordion_group(&a.clone().into()).is_none());
    run(
      &mut state,
      &mut config,
      a.clone(),
      &format!("ungroup --direction {direction}"),
    )
    .unwrap();
    run(&mut state, &mut config, b.clone(), "ungroup --all").unwrap();
    assert!(grouped.is_detached());
    assert!(accordion_group(&b.into()).is_none());
    assert_tree(&workspace);
  }
}

#[test]
fn extracts_indirect_leaf_and_dissolves_under_accordion_parent() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let d = TilingWindow::mock().call();
  let tiled = SplitContainer::mock()
    .tiling_direction(TilingDirection::Vertical)
    .tiling_containers(vec![a.clone().into(), b.clone().into()])
    .call();
  let grouped = group(vec![tiled.into(), c.clone().into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![grouped.clone().into(), d.into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  run(
    &mut state,
    &mut config,
    a.clone(),
    "ungroup --direction right",
  )
  .unwrap();
  assert!(accordion_group(&a.into()).is_none());
  assert_eq!(grouped.child_count(), 2);
  assert!((b.tiling_size() - 1.0 / 3.0).abs() < 0.0001);
  assert!((c.tiling_size() - 2.0 / 3.0).abs() < 0.0001);
  assert!((grouped.tiling_size() - 0.375).abs() < 0.0001);
  assert_tree(&workspace);

  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let inner = group(vec![b.clone().into(), c.clone().into()]);
  let outer = group(vec![
    inner.clone().into(),
    TilingWindow::mock().call().into(),
  ]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![outer.clone().into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  run(&mut state, &mut config, b.clone(), "ungroup --all").unwrap();
  assert!(inner.is_detached());
  let tiled_parent = b.parent().unwrap().as_split().unwrap().clone();
  assert_eq!(tiled_parent.layout(), ContainerLayout::Tiles);
  assert_eq!(tiled_parent.parent().unwrap().id(), outer.id());
  assert!(
    b.to_rect().unwrap().x() + b.to_rect().unwrap().width()
      <= c.to_rect().unwrap().x()
  );
  assert_tree(&workspace);
}

#[test]
fn directional_grouping_and_workspace_accordion_are_distinct() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let workspace = Workspace::mock()
    .layout(ContainerLayout::Accordion)
    .tiling_containers(vec![a.clone().into(), b.clone().into(), c.into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  run(&mut state, &mut config, a.clone(), "ungroup --all").unwrap();
  assert_eq!(workspace.layout(), ContainerLayout::Accordion);
  run(
    &mut state,
    &mut config,
    a.clone(),
    "group --direction right",
  )
  .unwrap();
  assert_eq!(
    accordion_group(&a.into()).unwrap().id(),
    accordion_group(&b.into()).unwrap().id()
  );
  assert_tree(&workspace);
}

#[test]
fn traversal_visits_each_node_once_and_focus_iterator_advances() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let floating = crate::models::NonTilingWindow::mock().call();
  let workspace = Workspace::mock()
    .tiling_containers(vec![a.clone().into(), b.clone().into()])
    .non_tiling_windows(vec![floating.clone()])
    .call();
  let visited = workspace
    .self_and_descendants()
    .map(|node| node.id())
    .collect::<Vec<_>>();
  assert_eq!(visited.len(), 4);
  assert_eq!(visited.iter().copied().collect::<HashSet<_>>().len(), 4);
  *workspace.borrow_child_focus_order_mut() =
    [floating.id(), uuid::Uuid::new_v4(), b.id(), a.id()].into();
  let mut focused = workspace.child_focus_order();
  assert_eq!(focused.next().unwrap().id(), floating.id());
  assert_eq!(focused.next().unwrap().id(), b.id());
  assert_eq!(focused.next().unwrap().id(), a.id());
  assert!(focused.next().is_none());
}

#[test]
fn resizes_group_outer_allocation_from_either_member_and_axis() {
  for axis in [TilingDirection::Horizontal, TilingDirection::Vertical] {
    let a = TilingWindow::mock().call();
    let b = TilingWindow::mock().call();
    let c = TilingWindow::mock().call();
    let grouped = group(vec![a.clone().into(), b.clone().into()]);
    grouped.set_tiling_direction(axis);
    let workspace = Workspace::mock()
      .tiling_containers(vec![grouped.clone().into(), c.clone().into()])
      .call();
    let (mut state, mut config) = manager(&workspace);
    grouped.set_tiling_size(0.7);
    c.set_tiling_size(0.3);
    let before = grouped.to_rect().unwrap().width();
    run(&mut state, &mut config, a.clone(), "resize --width 50px")
      .unwrap();
    assert!((grouped.to_rect().unwrap().width() - before - 50).abs() <= 1);
    run(&mut state, &mut config, b.clone(), "resize --width -50px")
      .unwrap();
    assert!((grouped.to_rect().unwrap().width() - before).abs() <= 1);
    run(&mut state, &mut config, b.clone(), "size --width 60%").unwrap();
    assert!((grouped.tiling_size() - 0.6).abs() < 0.0001);
    assert!((a.tiling_size() - 0.5).abs() < 0.0001);
    assert!((b.tiling_size() - 0.5).abs() < 0.0001);
    assert_tree(&workspace);
  }
}

#[test]
fn restores_group_mru_on_entry_and_changes_group_axis_explicitly() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let grouped = group(vec![a.clone().into(), b.clone().into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![grouped.clone().into(), c.clone().into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  set_focused_descendant(&a.clone().into(), None);
  set_focused_descendant(&c.clone().into(), None);
  run(&mut state, &mut config, c, "focus --direction left").unwrap();
  assert_eq!(state.focused_container().unwrap().id(), a.id());
  run(
    &mut state,
    &mut config,
    grouped.clone(),
    "set-tiling-direction vertical",
  )
  .unwrap();
  assert_eq!(grouped.tiling_direction(), TilingDirection::Vertical);
  assert_eq!(grouped.child_count(), 2);
  assert_eq!(a.parent().unwrap().id(), grouped.id());
  assert_tree(&workspace);
}

#[test]
fn new_tiles_skip_nested_groups_and_workspace_mode_stays_available() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let inner = group(vec![a.clone().into(), b.into()]);
  let outer = group(vec![inner.into(), c.into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![outer.clone().into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  let (parent, index) =
    tiling_insertion_target(&a.clone().into()).unwrap();
  assert_eq!(parent.id(), workspace.id());
  assert_eq!(index, outer.index() + 1);
  let floating = crate::models::NonTilingWindow::mock().call();
  attach_container(
    &floating.clone().into(),
    &workspace.clone().into(),
    None,
  )
  .unwrap();
  set_focused_descendant(&a.into(), None);
  run(&mut state, &mut config, floating.clone(), "set-tiling").unwrap();
  let tiled = state.container_by_id(floating.id()).unwrap();
  assert_eq!(tiled.parent().unwrap().id(), workspace.id());
  assert_eq!(outer.child_count(), 2);
  workspace.set_layout(ContainerLayout::Accordion);
  assert_eq!(
    tiling_insertion_target(&tiled).unwrap().0.id(),
    workspace.id()
  );
  assert_tree(&workspace);
}

#[test]
fn cleanup_preserves_groups_during_close_float_retile_and_workspace_moves()
{
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let d = TilingWindow::mock().call();
  let grouped =
    group(vec![a.clone().into(), b.clone().into(), c.clone().into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![grouped.clone().into(), d.clone().into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  crate::commands::window::unmanage_window(d.into(), &mut state).unwrap();
  assert_eq!(workspace.children()[0].id(), grouped.id());
  run(&mut state, &mut config, a.clone(), "set-floating").unwrap();
  let floating = state.container_by_id(a.id()).unwrap();
  assert_eq!(grouped.child_count(), 2);
  run(&mut state, &mut config, floating, "set-tiling").unwrap();
  assert_eq!(
    state
      .container_by_id(a.id())
      .unwrap()
      .parent()
      .unwrap()
      .id(),
    grouped.id()
  );
  assert_tree(&workspace);

  let target_window = TilingWindow::mock().call();
  let target_group = group(vec![
    target_window.clone().into(),
    TilingWindow::mock().call().into(),
  ]);
  let other = Workspace::mock()
    .name("2".into())
    .tiling_containers(vec![target_group.clone().into()])
    .call();
  attach_container(
    &other.clone().into(),
    &workspace.monitor().unwrap().into(),
    None,
  )
  .unwrap();
  run(&mut state, &mut config, b.clone(), "move --workspace 2").unwrap();
  assert_eq!(b.parent().unwrap().id(), other.id());
  assert_eq!(target_group.child_count(), 2);
  crate::commands::window::unmanage_window(c.into(), &mut state).unwrap();
  assert!(grouped.is_detached());
  assert_tree(&workspace);
  assert_tree(&other);
}

#[test]
fn extracts_into_tiles_under_an_accordion_parent() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let inner = group(vec![a.clone().into(), b.clone().into()]);
  let outer =
    group(vec![inner.into(), TilingWindow::mock().call().into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![outer.into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  run(
    &mut state,
    &mut config,
    a.clone(),
    "ungroup --direction right",
  )
  .unwrap();
  assert!(
    b.to_rect().unwrap().x() + b.to_rect().unwrap().width()
      <= a.to_rect().unwrap().x()
  );
  assert_eq!(
    a.parent().unwrap().as_split().unwrap().layout(),
    ContainerLayout::Tiles
  );
  assert_tree(&workspace);
}

#[test]
fn merging_nonfocused_window_preserves_recency_when_group_is_reentered() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let d = TilingWindow::mock().call();
  let grouped = group(vec![b.clone().into(), d.into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![
      a.clone().into(),
      grouped.clone().into(),
      c.clone().into(),
    ])
    .call();
  let (mut state, mut config) = manager(&workspace);
  set_focused_descendant(&b.clone().into(), None);
  set_focused_descendant(&a.clone().into(), None);
  set_focused_descendant(&c.clone().into(), None);
  run(
    &mut state,
    &mut config,
    a.clone(),
    &format!("group --with {}", b.id()),
  )
  .unwrap();
  assert_eq!(state.focused_container().unwrap().id(), c.id());
  run(&mut state, &mut config, c, "focus --direction left").unwrap();
  assert_eq!(state.focused_container().unwrap().id(), a.id());
  assert_tree(&workspace);
}

#[test]
fn mixed_geometry_stays_inside_group_on_either_side_with_scaled_padding() {
  for group_first in [true, false] {
    for axis in [TilingDirection::Horizontal, TilingDirection::Vertical] {
      for padding in [0, 30] {
        let gaps = wm_common::GapsConfig {
          accordion_padding: wm_platform::LengthValue::from_px(padding),
          ..Default::default()
        };
        let a = TilingWindow::mock().gaps_config(gaps.clone()).call();
        let b = TilingWindow::mock().gaps_config(gaps.clone()).call();
        let c = TilingWindow::mock().gaps_config(gaps.clone()).call();
        let grouped = SplitContainer::mock()
          .layout(ContainerLayout::Accordion)
          .tiling_direction(axis.clone())
          .gaps_config(gaps.clone())
          .tiling_containers(vec![a.clone().into(), b.clone().into()])
          .call();
        let children = if group_first {
          vec![grouped.clone().into(), c.clone().into()]
        } else {
          vec![c.clone().into(), grouped.clone().into()]
        };
        let workspace = Workspace::mock()
          .gaps_config(gaps)
          .tiling_containers(children)
          .call();
        let monitor = Monitor::mock()
          .scale_factor(2.0)
          .workspaces(vec![workspace.clone()])
          .call();
        let state = ManuallyDrop::new(WmState::mock());
        attach_container(
          &monitor.into(),
          &state.root_container.clone().into(),
          None,
        )
        .unwrap();
        let region = grouped.to_rect().unwrap();
        let other = c.to_rect().unwrap();
        for rect in [a.to_rect().unwrap(), b.to_rect().unwrap()] {
          assert!(rect.x() >= region.x() && rect.y() >= region.y());
          assert!(rect.x() + rect.width() <= region.x() + region.width());
          assert!(
            rect.y() + rect.height() <= region.y() + region.height()
          );
          if group_first {
            assert!(rect.x() + rect.width() <= other.x());
          } else {
            assert!(other.x() + other.width() <= rect.x());
          }
        }
        let first = a.to_rect().unwrap();
        assert_eq!(
          if axis == TilingDirection::Horizontal {
            region.width() - first.width()
          } else {
            region.height() - first.height()
          },
          padding * 2
        );
        if padding == 0 {
          assert_eq!(a.to_rect().unwrap(), b.to_rect().unwrap());
        }
        assert_tree(&workspace);
      }
    }
  }
}

#[test]
fn minimum_sized_allocations_can_grow_or_absorb_grouped_windows() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let grouped = group(vec![b.clone().into(), c.into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![a.clone().into(), grouped.clone().into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  run(&mut state, &mut config, b.clone(), "size --width 1%").unwrap();
  assert!((grouped.tiling_size() - 0.01).abs() < 0.0001);
  run(&mut state, &mut config, a.clone(), "size --width 50%").unwrap();
  assert!((grouped.tiling_size() - 0.5).abs() < 0.0001);
  assert_tree(&workspace);
  run(&mut state, &mut config, b.clone(), "size --width 1%").unwrap();
  run(
    &mut state,
    &mut config,
    a,
    &format!("group --with {}", b.id()),
  )
  .unwrap();
  assert!((grouped.tiling_size() - 1.0).abs() < 0.0001);
  assert_tree(&workspace);
}

#[test]
fn extraction_below_minimum_keeps_sibling_redistribution_positive() {
  let a = TilingWindow::mock().call();
  let b = TilingWindow::mock().call();
  let c = TilingWindow::mock().call();
  let grouped = group(vec![b.clone().into(), c.clone().into()]);
  let workspace = Workspace::mock()
    .tiling_containers(vec![a.clone().into(), grouped.into()])
    .call();
  let (mut state, mut config) = manager(&workspace);
  run(&mut state, &mut config, b.clone(), "size --width 1%").unwrap();
  run(
    &mut state,
    &mut config,
    b.clone(),
    "ungroup --direction left",
  )
  .unwrap();
  assert!((b.tiling_size() - 0.005).abs() < 0.0001);
  assert!((c.tiling_size() - 0.005).abs() < 0.0001);
  run(&mut state, &mut config, b, "size --width 30%").unwrap();
  assert!((c.tiling_size() - 0.005).abs() < 0.0001);
  run(&mut state, &mut config, a, "ignore").unwrap();
  assert!((c.tiling_size() - 0.005).abs() < 0.0001);
  assert_tree(&workspace);
}

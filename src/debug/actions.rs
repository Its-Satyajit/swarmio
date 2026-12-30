//! UI interaction primitives used by the bridge and tests.
//!
//! These go through GPUI's real accessibility actions and input dispatch, so
//! they exercise the same handlers as pointer and keyboard input.

use crate::debug::protocol::BridgeError;
use gpui::accesskit::{Action, NodeId, TreeUpdate};
use gpui::{
    App, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Window, point, px,
};
use serde_json::{Value, json};

/// Force the accessibility tree and synchronously paint the current frame.
pub fn ensure_frame(window: &mut Window, cx: &mut App) {
    window.set_a11y_forced(true);
    window.refresh();
    window.draw(cx).clear(cx);
}

fn find_node_id(update: &TreeUpdate, element_id: &str) -> Option<NodeId> {
    update
        .nodes
        .iter()
        .find(|(_, node)| node.author_id() == Some(element_id))
        .map(|(id, _)| *id)
}

fn lookup_node(window: &Window, element_id: &str) -> Result<(NodeId, String), BridgeError> {
    let update = window.a11y_tree().ok_or_else(|| {
        BridgeError::new(
            "tree_unavailable",
            "accessibility tree is not built; force accessibility in a debug build",
        )
    })?;
    let node_id = find_node_id(update, element_id).ok_or_else(|| {
        BridgeError::new(
            "element_not_found",
            format!("no visible component with id '{element_id}'"),
        )
    })?;
    let node = update
        .nodes
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, node)| node)
        .ok_or_else(|| BridgeError::new("element_not_found", "node disappeared"))?;
    if node.is_disabled() {
        return Err(BridgeError::new(
            "element_disabled",
            format!("component '{element_id}' is disabled"),
        ));
    }
    let role = format!("{:?}", node.role());
    Ok((node_id, role))
}

/// The first node in `root`'s subtree that can take an accessibility `Click`.
///
/// The app's components put the stable id on a wrapper `div` and the click
/// handler on the kit control inside it, so the node the bridge looks up by id
/// often has no action of its own — its child does. Depth-first, so the
/// nearest clickable descendant wins.
fn clickable_descendant(update: &TreeUpdate, root: NodeId) -> Option<NodeId> {
    let node = |id: NodeId| {
        update
            .nodes
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .map(|(_, node)| node)
    };
    if node(root).is_some_and(|node| node.supports_action(Action::Click)) {
        return Some(root);
    }
    let mut queue: std::collections::VecDeque<NodeId> = node(root)
        .map(|node| node.children().iter().copied().collect())
        .unwrap_or_default();
    while let Some(id) = queue.pop_front() {
        let Some(candidate) = node(id) else {
            continue;
        };
        if candidate.supports_action(Action::Click) {
            return Some(id);
        }
        queue.extend(candidate.children().iter().copied());
    }
    None
}

fn node_info(window: &Window, node_id: NodeId) -> Value {
    let update = window.a11y_tree();
    let node = update.and_then(|update| {
        update
            .nodes
            .iter()
            .find(|(id, _)| *id == node_id)
            .map(|(_, node)| node)
    });
    json!({
        "accesskit_id": node_id.0.to_string(),
        "element_id": node.and_then(|node| node.author_id()),
        "role": node.map(|node| format!("{:?}", node.role())),
        "label": node.and_then(|node| node.label()),
        "bounds": window.a11y_node_bounds(node_id).map(|bounds| json!({
            "x": bounds.origin.x.as_f32(),
            "y": bounds.origin.y.as_f32(),
            "width": bounds.size.width.as_f32(),
            "height": bounds.size.height.as_f32(),
        })),
    })
}

/// Click a component by its stable ID using the accessibility Click action.
pub fn click_element(
    window: &mut Window,
    cx: &mut App,
    element_id: &str,
) -> Result<Value, BridgeError> {
    let (node_id, role) = lookup_node(window, element_id)?;
    // An element with its own `on_click` exposes `Click`; the app's components
    // put the stable id on a wrapper `div` and the handler on the kit control
    // inside it, so the action goes to the nearest clickable descendant.
    let action_node = window
        .a11y_tree()
        .and_then(|update| clickable_descendant(update, node_id));
    if let Some(action_node) = action_node {
        window.perform_a11y_action(action_node, Action::Click, None, cx);
        return Ok(json!({
            "action": "click",
            "target": node_info(window, node_id),
            "role": role,
            "method": if action_node == node_id {
                "a11y_click"
            } else {
                "a11y_click_descendant"
            },
        }));
    }
    // Elements with only pointer handlers have no action at all: click their
    // bounds with real pointer events instead.
    let Some(target) = window.a11y_node_bounds(node_id) else {
        return Err(BridgeError::new(
            "element_not_actionable",
            format!("component '{element_id}' has no click action or bounds"),
        ));
    };
    let centre = target.center();
    click_point(
        window,
        cx,
        f64::from(centre.x.as_f32()),
        f64::from(centre.y.as_f32()),
    )
}

/// Click at window coordinates (logical pixels), for canvas/video areas that
/// have no stable component ID. Prefer [`click_element`] where possible.
pub fn click_point(
    window: &mut Window,
    cx: &mut App,
    x: f64,
    y: f64,
) -> Result<Value, BridgeError> {
    let viewport = window.viewport_size();
    if x < 0.0
        || y < 0.0
        || x > f64::from(viewport.width.as_f32())
        || y > f64::from(viewport.height.as_f32())
    {
        return Err(BridgeError::new(
            "out_of_bounds",
            format!(
                "click point ({x}, {y}) is outside the {}x{} window",
                viewport.width.as_f32(),
                viewport.height.as_f32()
            ),
        ));
    }
    let position = point(px(x as f32), px(y as f32));
    let modifiers = Modifiers::default();
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        }),
        cx,
    );
    Ok(json!({
        "action": "click",
        "x": x,
        "y": y,
        "method": "pointer_events",
    }))
}

/// Focus a component by stable ID using the accessibility Focus action.
pub fn focus_element(
    window: &mut Window,
    cx: &mut App,
    element_id: &str,
) -> Result<Value, BridgeError> {
    let (node_id, _role) = lookup_node(window, element_id)?;
    window.perform_a11y_action(node_id, Action::Focus, None, cx);
    Ok(json!({
        "action": "focus",
        "target": node_info(window, node_id),
    }))
}

/// Type text into an optional component (or the currently focused element).
pub fn type_text(
    window: &mut Window,
    cx: &mut App,
    element_id: Option<&str>,
    text: &str,
) -> Result<Value, BridgeError> {
    if let Some(element_id) = element_id {
        focus_element(window, cx, element_id)?;
    }
    let mut sent = 0usize;
    for ch in text.chars() {
        let keystroke = Keystroke {
            modifiers: Modifiers::none(),
            key: ch.to_string(),
            key_char: Some(ch.to_string()),
        };
        window.dispatch_keystroke(keystroke, cx);
        sent += 1;
    }
    Ok(json!({
        "action": "type_text",
        "element_id": element_id,
        "characters": sent,
    }))
}

/// Dispatch one keystroke (for example `"space"`, `"Tab"`, `"ctrl-s"`).
pub fn press_key(window: &mut Window, cx: &mut App, key: &str) -> Result<Value, BridgeError> {
    let keystroke = Keystroke::parse(key)
        .map_err(|error| BridgeError::new("invalid_key", error.to_string()))?;
    let handled = window.dispatch_keystroke(keystroke, cx);
    Ok(json!({
        "action": "press_key",
        "key": key,
        "handled": handled,
    }))
}

//! Pinned chats change places: dragged by the mouse, or with Ctrl+Shift+Up and Down on the row
//! that has the focus.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib, graphene};
use tdlib_rs::enums::ChatList;
use tdlib_rs::functions;

use super::drop::chat_at;
use crate::libs::tdlib::{self, call};
use crate::modules::store::{self, SharedStore};

const DRAGGED_CLASS: &str = "dragged-row";
const ABOVE_CLASS: &str = "drop-above";
const BELOW_CLASS: &str = "drop-below";

/// Where the dragged chat would go.
struct Place {
    /// The pinned chat next to it.
    chat_id: i64,
    is_below: bool,
    row: glib::WeakRef<gtk::Widget>,
}

impl Place {
    fn class(&self) -> &'static str {
        if self.is_below {
            BELOW_CLASS
        } else {
            ABOVE_CLASS
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(row) = self.row.upgrade() {
            row.remove_css_class(self.class());
        }
    }
}

#[derive(Clone)]
struct Pins {
    store: SharedStore,
    list: ChatList,
    on_error: Rc<dyn Fn(String)>,
}

pub fn install(
    view: &gtk::ListView,
    store: SharedStore,
    list: ChatList,
    on_error: impl Fn(String) + 'static,
) {
    let pins = Pins {
        store,
        list,
        on_error: Rc::new(on_error),
    };
    add_drag(view, &pins);
    add_drop(view, &pins);
    add_keys(view, pins);
}

impl Pins {
    fn order(&self) -> Vec<i64> {
        let store = self.store.borrow();
        let mut chats: Vec<_> = (store.chats.values())
            .filter(|chat| store::is_pinned(chat, &self.list))
            .collect();
        chats.sort_by_key(|chat| std::cmp::Reverse(store::list_order(chat, &self.list)));
        chats.iter().map(|chat| chat.id).collect()
    }

    /// The rows follow once TDLib reports the new order.
    fn send(&self, order: Vec<i64>) {
        let request = functions::set_pinned_chats(self.list.clone(), order, tdlib::client_id());
        let on_error = self.on_error.clone();
        relm4::spawn_local(async move {
            if let Err(error) = call(request).await {
                on_error(error.to_string());
            }
        });
    }
}

fn add_drag(view: &gtk::ListView, pins: &Pins) {
    let drag = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .build();
    let dragged: Rc<RefCell<Option<(gtk::Widget, i32, i32)>>> = Rc::default();
    let (pins, row) = (pins.clone(), dragged.clone());
    drag.connect_prepare(move |drag, x, y| {
        let view = drag.widget()?;
        let (chat_id, widget) = chat_at(&view, x, y)?;
        let order = pins.order();
        if order.len() < 2 || !order.contains(&chat_id) {
            return None;
        }
        let point = point_in(&view, &widget, x, y)?;
        row.replace(Some((widget, point.x() as i32, point.y() as i32)));
        Some(gdk::ContentProvider::for_value(&chat_id.to_value()))
    });
    let row = dragged.clone();
    drag.connect_drag_begin(move |_, drag| {
        if let Some((row, x, y)) = &*row.borrow() {
            let picture =
                gtk::Picture::for_paintable(&gtk::WidgetPaintable::new(Some(row)).current_image());
            picture.add_css_class("dragged-chat");
            if let Ok(icon) = gtk::DragIcon::for_drag(drag).downcast::<gtk::DragIcon>() {
                icon.set_child(Some(&picture));
            }
            drag.set_hotspot(*x, *y);
            row.add_css_class(DRAGGED_CLASS);
        }
    });
    drag.connect_drag_end(move |_, _, _| {
        if let Some((row, ..)) = dragged.take() {
            row.remove_css_class(DRAGGED_CLASS);
        }
    });
    view.add_controller(drag);
}

fn add_drop(view: &gtk::ListView, pins: &Pins) {
    let target = gtk::DropTarget::new(glib::Type::I64, gdk::DragAction::MOVE);
    let place: Rc<RefCell<Option<Place>>> = Rc::default();
    let follow = {
        let (pins, place) = (pins.clone(), place.clone());
        move |target: &gtk::DropTarget, x: f64, y: f64| {
            place.take();
            let found = (target.widget()).and_then(|view| place_at(&view, &pins.order(), x, y));
            let Some(found) = found else {
                return gdk::DragAction::empty();
            };
            if let Some(row) = found.row.upgrade() {
                row.add_css_class(found.class());
            }
            place.replace(Some(found));
            gdk::DragAction::MOVE
        }
    };
    target.connect_enter(follow.clone());
    target.connect_motion(follow);
    let left = place.clone();
    target.connect_leave(move |_| {
        left.take();
    });
    let pins = pins.clone();
    target.connect_drop(move |_, value, _, _| {
        let (Some(place), Ok(chat_id)) = (place.take(), value.get::<i64>()) else {
            return false;
        };
        if let Some(order) = moved(&pins.order(), chat_id, place.chat_id, place.is_below) {
            pins.send(order);
        }
        true
    });
    view.add_controller(target);
}

fn place_at(view: &gtk::Widget, order: &[i64], x: f64, y: f64) -> Option<Place> {
    let (chat_id, row) = chat_at(view, x, y).filter(|(id, _)| order.contains(id))?;
    let y = point_in(view, &row, x, y)?.y();
    Some(Place {
        chat_id,
        is_below: y > row.height() as f32 / 2.0,
        row: row.downgrade(),
    })
}

fn point_in(view: &gtk::Widget, row: &gtk::Widget, x: f64, y: f64) -> Option<graphene::Point> {
    view.compute_point(row, &graphene::Point::new(x as f32, y as f32))
}

fn add_keys(view: &gtk::ListView, pins: Pins) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |keys, key, _, modifiers| {
        let step = match key {
            gdk::Key::Up => -1,
            gdk::Key::Down => 1,
            _ => return glib::Propagation::Proceed,
        };
        let both = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
        if !modifiers.contains(both) {
            return glib::Propagation::Proceed;
        }
        let order = pins.order();
        let neighbour = (keys.widget())
            .and_then(|view| view.focus_child())
            .and_then(|row| row.first_child()?.widget_name().parse::<i64>().ok())
            .and_then(|id| {
                let from = order.iter().position(|other| *other == id)?;
                Some((id, *order.get(from.checked_add_signed(step)?)?))
            });
        if let Some((id, other)) = neighbour
            && let Some(order) = moved(&order, id, other, step > 0)
        {
            pins.send(order);
        }
        glib::Propagation::Stop
    });
    view.add_controller(keys);
}

/// The order with a chat right above or below another one, unless it is there already.
fn moved(order: &[i64], chat_id: i64, other: i64, is_below: bool) -> Option<Vec<i64>> {
    let mut new: Vec<i64> = order.to_vec();
    new.retain(|id| *id != chat_id);
    // It may have been unpinned on another device meanwhile.
    if new.len() == order.len() {
        return None;
    }
    let at = new.iter().position(|id| *id == other)? + usize::from(is_below);
    new.insert(at, chat_id);
    (new != order).then_some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_goes_next_to_another() {
        let order = [1, 2, 3, 4];
        assert_eq!(moved(&order, 4, 1, false), Some(vec![4, 1, 2, 3]));
        assert_eq!(moved(&order, 1, 3, true), Some(vec![2, 3, 1, 4]));
        assert_eq!(moved(&order, 1, 3, false), Some(vec![2, 1, 3, 4]));
        // Already there, onto itself, and no longer pinned.
        assert_eq!(moved(&order, 2, 1, true), None);
        assert_eq!(moved(&order, 2, 2, true), None);
        assert_eq!(moved(&order, 9, 1, true), None);
    }
}

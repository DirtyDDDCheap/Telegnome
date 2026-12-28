//! Style classes that only cost something when they change. GTK works out the look of a widget
//! and of all that is inside it anew each time its classes are set, even to the same ones.

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

pub trait Classes {
    /// Like `set_css_classes`. For all that runs again and again: views, and rows of lists.
    fn put_css_classes(&self, classes: &[&str]);
}

impl<T: IsA<gtk::Widget>> Classes for T {
    fn put_css_classes(&self, classes: &[&str]) {
        if !is_same(&self.css_classes(), classes) {
            self.set_css_classes(classes);
        }
    }
}

/// GTK keeps them in an order of its own.
fn is_same(old: &[glib::GString], new: &[&str]) -> bool {
    old.iter().all(|class| new.contains(&class.as_str()))
        && new
            .iter()
            .all(|class| old.iter().any(|other| other.as_str() == *class))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_does_not_matter() {
        let old = ["muted", "badge"].map(glib::GString::from);
        assert!(is_same(&old, &["badge", "muted"]));
        assert!(!is_same(&old, &["badge"]));
        assert!(!is_same(&old, &["badge", "muted", "dot"]));
        assert!(is_same(&[], &[]));
    }
}

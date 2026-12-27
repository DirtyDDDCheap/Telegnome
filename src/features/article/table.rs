//! The dialog that edits a table.

use std::cell::{self, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use relm4::adw;
use relm4::adw::prelude::*;
use relm4::gtk;
use relm4::gtk::gio;
use tdlib_rs::enums::{PageBlockHorizontalAlignment as Align, PageBlockVerticalAlignment};
use tdlib_rs::types::{PageBlockTable, PageBlockTableCell};

use super::cell::{Cell, add_actions, apply_dialog};
use super::document::plain;
use crate::components::widgets::{ask_before_discarding, icon_button, popup_menu};

const CELL_WIDTH: i32 = 120;
/// Until Telegram tells its own limit.
pub const COLUMNS_MAX: usize = 20;

#[derive(Clone)]
struct Field {
    cell: Cell,
    source: PageBlockTableCell,
}

struct Editor {
    grid: gtk::Grid,
    rows: RefCell<Vec<Vec<Field>>>,
    /// The row and column that the menu is about.
    place: cell::Cell<(usize, usize)>,
    columns_max: usize,
}

/// Cells over several rows or columns can't be edited.
pub fn can_edit(table: &PageBlockTable) -> bool {
    let columns = table.cells.first().map_or(0, Vec::len);
    let is_simple = |cell: &PageBlockTableCell| cell.colspan <= 1 && cell.rowspan <= 1;
    columns > 0
        && table
            .cells
            .iter()
            .all(|row| row.len() == columns && row.iter().all(is_simple))
}

fn empty_cell(is_header: bool, align: Align) -> PageBlockTableCell {
    PageBlockTableCell {
        text: Some(plain("")),
        is_header,
        colspan: 1,
        rowspan: 1,
        align,
        valign: PageBlockVerticalAlignment::Middle,
    }
}

pub fn new_table() -> PageBlockTable {
    let row = |is_header| vec![empty_cell(is_header, Align::Left); 3];
    PageBlockTable {
        caption: None,
        cells: vec![row(true), row(false), row(false)],
        is_bordered: true,
        is_striped: false,
        is_compact: false,
    }
}

pub fn present(
    parent: &impl IsA<gtk::Widget>,
    table: &PageBlockTable,
    columns_max: usize,
    on_apply: impl Fn(PageBlockTable) + 'static,
) {
    let grid = gtk::Grid::builder()
        .css_classes(["article-table"])
        .halign(gtk::Align::Center)
        .build();
    let editor = Rc::new(Editor {
        grid: grid.clone(),
        rows: RefCell::default(),
        place: cell::Cell::default(),
        columns_max,
    });
    let rows = table.cells.iter();
    let rows = rows.map(|row| row.iter().map(|cell| editor.field(cell)).collect());
    editor.rows.replace(rows.collect());
    editor.arrange();

    let switch = |title: String, is_active| {
        adw::SwitchRow::builder()
            .title(title)
            .active(is_active)
            .build()
    };
    let has_header = table.cells[0].iter().all(|cell| cell.is_header);
    let header_row = switch(gettext("Header Row"), has_header);
    let borders = switch(gettext("Borders"), table.is_bordered);
    let stripes = switch(gettext("Striped Rows"), table.is_striped);
    let compact = switch(gettext("Compact"), table.is_compact);
    let caption = Cell::new(
        &table.caption.clone().unwrap_or_else(|| plain("")),
        &gettext("Caption"),
    );
    let options = adw::PreferencesGroup::new();
    for row in [&header_row, &borders, &stripes, &compact] {
        options.add(row);
    }
    let caption_label = gtk::Label::builder()
        .label(gettext("Caption"))
        .css_classes(["heading"])
        .xalign(0.0)
        .build();
    let caption_frame = gtk::Frame::builder().child(&caption.view).build();

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(6)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    let table_scroller = gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&grid)
        .build();
    content.append(&table_scroller);
    content.append(&caption_label);
    content.append(&caption_frame);
    content.append(&options);
    let page = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .vexpand(true)
        .child(&content)
        .build();

    let header_switch = header_row.clone();
    let edited = editor.clone();
    let read = Rc::new(move || {
        let caption = caption.text();
        PageBlockTable {
            caption: (!super::document::is_blank(&caption)).then_some(caption),
            cells: edited.cells(header_row.is_active()),
            is_bordered: borders.is_active(),
            is_striped: stripes.is_active(),
            is_compact: compact.is_active(),
        }
    });
    let table = read.clone();
    let (dialog, apply) = apply_dialog(&gettext("Table"), &page, 560, move || on_apply(table()));
    let weak = Rc::downgrade(&editor);
    header_switch.connect_active_notify(move |switch| {
        if let Some(editor) = weak.upgrade() {
            editor.show_header(switch.is_active());
        }
    });
    editor.show_header(has_header);

    let first = read();
    ask_before_discarding(&dialog, move || read() != first);

    dialog.set_content_height(620);
    let tools = icon_button("ggram-table-symbolic", &gettext("Rows and Columns"));
    if let Some(header) = apply
        .ancestor(adw::HeaderBar::static_type())
        .and_downcast::<adw::HeaderBar>()
    {
        header.pack_end(&tools);
    }
    let weak = Rc::downgrade(&editor);
    let run = move |name: &'static str| {
        if let Some(editor) = weak.upgrade() {
            editor.change(name);
        }
    };
    let names: Vec<_> = ACTIONS.iter().map(|(name, _)| *name).collect();
    add_actions(&dialog, "table", &names, run);
    // Held by the button, so as long as the dialog is there.
    tools.connect_clicked(move |button| {
        let menu = editor.menu();
        popup_menu(Some(button.upcast_ref()), &menu, 0.0, 0.0, &|_| {});
    });
    dialog.present(Some(parent));
}

type Label = fn() -> String;

const ACTIONS: &[(&str, Label)] = &[
    ("row-above", || gettext("Add Row Above")),
    ("row-below", || gettext("Add Row Below")),
    ("column-left", || gettext("Add Column Left")),
    ("column-right", || gettext("Add Column Right")),
    ("align-left", || gettext("Align Left")),
    ("align-center", || gettext("Align Center")),
    ("align-right", || gettext("Align Right")),
    ("delete-row", || gettext("Delete Row")),
    ("delete-column", || gettext("Delete Column")),
];

impl Editor {
    fn field(self: &Rc<Self>, source: &PageBlockTableCell) -> Field {
        let text = source.text.clone().unwrap_or_else(|| plain(""));
        let cell = Cell::new(&text, &gettext("Cell"));
        cell.view.set_width_request(CELL_WIDTH);
        cell.view.set_justification(match source.align {
            Align::Left => gtk::Justification::Left,
            Align::Center => gtk::Justification::Center,
            Align::Right => gtk::Justification::Right,
        });
        let focus = gtk::EventControllerFocus::new();
        let (this, view) = (Rc::downgrade(self), cell.view.downgrade());
        focus.connect_enter(move |_| {
            if let (Some(this), Some(view)) = (this.upgrade(), view.upgrade()) {
                this.remember(&view);
            }
        });
        cell.view.add_controller(focus);
        Field {
            cell,
            source: source.clone(),
        }
    }

    fn remember(&self, view: &gtk::TextView) {
        for (row, fields) in self.rows.borrow().iter().enumerate() {
            if let Some(column) = fields.iter().position(|field| field.cell.view == *view) {
                self.place.set((row, column));
            }
        }
    }

    fn arrange(&self) {
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        for (row, fields) in (0..).zip(self.rows.borrow().iter()) {
            for (column, field) in (0..).zip(fields) {
                self.grid.attach(&field.cell.view, column, row, 1, 1);
            }
        }
    }

    fn show_header(&self, has_header: bool) {
        for (row, fields) in self.rows.borrow().iter().enumerate() {
            for field in fields {
                if row == 0 && has_header {
                    field.cell.view.add_css_class("header");
                } else {
                    field.cell.view.remove_css_class("header");
                }
            }
        }
    }

    fn menu(&self) -> gio::Menu {
        let rows = self.rows.borrow();
        let (height, width) = (rows.len(), rows[0].len());
        let menu = gio::Menu::new();
        for (name, label) in ACTIONS {
            let can = match *name {
                "column-left" | "column-right" => width < self.columns_max,
                "delete-row" => height > 1,
                "delete-column" => width > 1,
                _ => true,
            };
            if can {
                menu.append(Some(&label()), Some(&format!("table.{name}")));
            }
        }
        menu
    }

    fn change(self: &Rc<Self>, name: &str) {
        let (row, column) = self.place.get();
        let has_header = self.rows.borrow()[0][0].cell.view.has_css_class("header");
        let mut place = (row, column);
        match name {
            "row-above" | "row-below" => {
                let at = row + usize::from(name == "row-below");
                let aligns: Vec<_> = self.rows.borrow()[row]
                    .iter()
                    .map(|field| field.source.align.clone())
                    .collect();
                let fields = aligns
                    .into_iter()
                    .map(|align| self.field(&empty_cell(false, align)));
                let fields = fields.collect();
                self.rows.borrow_mut().insert(at, fields);
                place.0 = at;
            }
            "column-left" | "column-right" => {
                let at = column + usize::from(name == "column-right");
                let height = self.rows.borrow().len();
                for row in 0..height {
                    let field = self.field(&empty_cell(false, Align::Left));
                    self.rows.borrow_mut()[row].insert(at, field);
                }
                place.1 = at;
            }
            "delete-row" => {
                self.rows.borrow_mut().remove(row);
                place.0 = row.min(self.rows.borrow().len() - 1);
            }
            "delete-column" => {
                for fields in self.rows.borrow_mut().iter_mut() {
                    fields.remove(column);
                }
                place.1 = column.min(self.rows.borrow()[0].len() - 1);
            }
            _ => {
                let (align, side) = match name {
                    "align-center" => (Align::Center, gtk::Justification::Center),
                    "align-right" => (Align::Right, gtk::Justification::Right),
                    _ => (Align::Left, gtk::Justification::Left),
                };
                for fields in self.rows.borrow_mut().iter_mut() {
                    fields[column].source.align = align.clone();
                    fields[column].cell.view.set_justification(side);
                }
            }
        }
        self.arrange();
        self.show_header(has_header);
        let view = self.rows.borrow()[place.0][place.1].cell.view.clone();
        view.grab_focus();
    }

    fn cells(&self, has_header: bool) -> Vec<Vec<PageBlockTableCell>> {
        let rows = self.rows.borrow();
        let had_header = rows[0].iter().all(|field| field.source.is_header);
        let rows = rows.iter().enumerate().map(|(row, fields)| {
            let cells = fields.iter().map(|field| PageBlockTableCell {
                text: Some(field.cell.text()),
                // The first cells of the other rows can be headers too.
                is_header: match row {
                    0 => has_header || (!had_header && field.source.is_header),
                    _ => field.source.is_header,
                },
                ..field.source.clone()
            });
            cells.collect()
        });
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_with_wide_cells_are_left_alone() {
        let mut table = new_table();
        assert!(can_edit(&table));
        table.cells[1][0].colspan = 2;
        assert!(!can_edit(&table));
        table.cells[1][0].colspan = 1;
        table.cells[2].pop();
        assert!(!can_edit(&table));
    }
}

//! Places the pictures of an album: all of them get smaller in a narrow chat, and none loses its
//! sides.

use std::cell::RefCell;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use relm4::gtk::subclass::prelude::*;

use super::album::{GAP, WIDTH, layout};

const MIN_WIDTH: i32 = 96;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct AlbumGrid {
        pub sizes: RefCell<Vec<(i32, i32)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AlbumGrid {
        const NAME: &'static str = "GgramAlbumGrid";
        type Type = super::AlbumGrid;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for AlbumGrid {}

    impl LayoutManagerImpl for AlbumGrid {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            _widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                return (MIN_WIDTH, WIDTH, -1, -1);
            }
            let sizes = self.sizes.borrow();
            let height_at = |width: i32| {
                let rows = layout(&sizes, width.clamp(MIN_WIDTH, WIDTH));
                let gaps = GAP * (rows.len() as i32 - 1).max(0);
                rows.iter().map(|row| row[0].1).sum::<i32>() + gaps
            };
            if for_size < 0 {
                return (height_at(MIN_WIDTH), height_at(WIDTH), -1, -1);
            }
            (height_at(for_size), height_at(for_size), -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, _height: i32, _baseline: i32) {
            let sizes = self.sizes.borrow();
            let mut tiles = std::iter::successors(widget.first_child(), |tile| tile.next_sibling());
            let mut y = 0;
            // Where there is more room, they get wider but not higher.
            let laid_out = width.clamp(MIN_WIDTH, WIDTH);
            for row in layout(&sizes, laid_out) {
                let (mut x, height) = (0, row[0].1);
                let count = row.len();
                for (index, ((tile_width, _), tile)) in row.into_iter().zip(&mut tiles).enumerate()
                {
                    // The last one gets what rounding left.
                    let tile_width = if index + 1 == count {
                        width - x
                    } else {
                        tile_width * width.max(laid_out) / laid_out
                    };
                    let (least, ..) = tile.measure(gtk::Orientation::Horizontal, -1);
                    let tile_width = tile_width.max(least);
                    let (least, ..) = tile.measure(gtk::Orientation::Vertical, tile_width);
                    let place = gtk::Allocation::new(x, y, tile_width, height.max(least));
                    tile.size_allocate(&place, -1);
                    x += tile_width + GAP;
                }
                y += height + GAP;
            }
        }
    }
}

glib::wrapper! {
    pub struct AlbumGrid(ObjectSubclass<imp::AlbumGrid>)
        @extends gtk::LayoutManager;
}

impl Default for AlbumGrid {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl AlbumGrid {
    /// `sizes` are those of the pictures themselves.
    pub fn show(&self, sizes: Vec<(i32, i32)>) {
        self.imp().sizes.replace(sizes);
        self.layout_changed();
    }
}

//! The reading view. It draws the areas of callouts behind their text.
use crate::presentation::CALLOUTS;
use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

glib::wrapper! {
    pub struct Reader(ObjectSubclass<area::Reader>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

/// First and last character, and the index of the colour.
pub type Area = (i32, i32, usize);

impl Reader {
    pub fn new() -> Self {
        glib::Object::new()
    }
    /// What else is drawn below the text: the shapes that both text views of a note have.
    pub fn draw_with(&self, painter: impl Fn(&gtk::Snapshot, bool) + 'static) {
        self.imp().painter.replace(Some(Box::new(painter)));
    }
    pub fn show_callouts(view: &gtk::TextView, areas: Vec<Area>) {
        if let Some(reader) = view.downcast_ref::<Self>() {
            reader.imp().areas.replace(areas);
            reader.queue_draw();
        }
    }
    pub fn set_dark(view: &gtk::TextView, dark: bool) {
        if let Some(reader) = view.downcast_ref::<Self>() {
            reader.imp().dark.set(dark);
            reader.queue_draw();
        }
    }
}

mod area {
    use super::*;

    #[derive(Default)]
    pub struct Reader {
        pub areas: RefCell<Vec<Area>>,
        pub dark: Cell<bool>,
        pub painter: RefCell<Option<Box<dyn Fn(&gtk::Snapshot, bool)>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Reader {
        const NAME: &'static str = "SanukiteReader";
        type Type = super::Reader;
        type ParentType = gtk::TextView;
    }
    impl ObjectImpl for Reader {}
    impl WidgetImpl for Reader {}
    impl TextViewImpl for Reader {
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            if layer == gtk::TextViewLayer::BelowText {
                self.draw(&snapshot);
            }
            if let Some(painter) = &*self.painter.borrow() {
                painter(&snapshot, layer == gtk::TextViewLayer::AboveText);
            }
            self.parent_snapshot_layer(layer, snapshot);
        }
    }
    impl Reader {
        fn draw(&self, snapshot: &gtk::Snapshot) {
            let areas = self.areas.borrow();
            super::draw(self.obj().upcast_ref(), snapshot, &areas, self.dark.get());
        }
    }
}

/// The ground and the bar of the callouts that can be seen.
pub fn draw(view: &gtk::TextView, snapshot: &gtk::Snapshot, areas: &[Area], dark: bool) {
    {
        {
            let buffer = view.buffer();
            let seen = view.visible_rect();
            let (first, _) = view.line_at_y(seen.y());
            let (last, _) = view.line_at_y(seen.y() + seen.height());
            let (first, last) = (first.offset(), last.offset());
            let gone = buffer.tag_table().lookup("gone");
            for &(start, end, tone) in areas.iter().take_while(|a| a.0 <= last) {
                if end <= first {
                    continue;
                }
                let from = buffer.iter_at_offset(start);
                if gone.as_ref().is_some_and(|gone| from.has_tag(gone)) {
                    continue;
                }
                let (top, _) = view.line_yrange(&from);
                let mut below = buffer.iter_at_offset(end - 1);
                let (bottom, height) = view.line_yrange(&below);
                // It reaches over its lines where the page is empty beside it, and not over a block.
                let mut above = from;
                let free = |line: &gtk::TextIter| line.ends_line() && !line.is_end();
                let head = if !above.backward_line() || free(&above) {
                    5
                } else {
                    0
                };
                let foot = if !below.forward_line() || free(&below) {
                    5
                } else {
                    0
                };
                let left = (view.iter_location(&from).x() - 18) as f32;
                let right = (view.width() - view.right_margin()) as f32;
                let area = graphene::Rect::new(
                    left,
                    (top - head) as f32,
                    (right - left).max(1.),
                    (bottom + height - top + head + foot) as f32,
                );
                let (_, light, dim) = CALLOUTS[tone];
                let Ok(color) = gdk::RGBA::parse(if dark { dim } else { light }) else {
                    continue;
                };
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(area, 6.));
                snapshot.append_color(&color.with_alpha(0.1), &area);
                let bar = graphene::Rect::new(left, area.y(), 3., area.height());
                snapshot.append_color(&color, &bar);
                snapshot.pop();
            }
        }
    }
}

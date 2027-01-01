//! The two text views of a note. Below the text they draw what the characters cannot show: the
//! bar of a quote, the ground of code, the box of a task, the dot of a list and a rule.
use super::*;
use gtk::subclass::prelude::*;
use sourceview5::subclass::prelude::*;

/// Draws below the text, or above it where the answer is asked for.
type Painter = Box<dyn Fn(&gtk::Snapshot, bool)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Editor {
        pub painter: RefCell<Option<Painter>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Editor {
        const NAME: &'static str = "SanukiteEditor";
        type Type = super::Editor;
        type ParentType = sourceview5::View;
    }
    impl ObjectImpl for Editor {}
    impl WidgetImpl for Editor {}
    impl TextViewImpl for Editor {
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            let painter = self.painter.borrow();
            if let Some(painter) = &*painter {
                painter(&snapshot, layer == gtk::TextViewLayer::AboveText);
            }
            self.parent_snapshot_layer(layer, snapshot);
        }
    }
    impl ViewImpl for Editor {}

    #[derive(Default)]
    pub struct Words {
        pub label: RefCell<Option<gtk::Label>>,
        pub(crate) signs: RefCell<presentation::Signs>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Words {
        const NAME: &'static str = "SanukiteWords";
        type Type = super::Words;
        type ParentType = gtk::Widget;
        fn class_init(class: &mut Self::Class) {
            class.set_layout_manager_type::<gtk::BinLayout>();
        }
    }
    impl ObjectImpl for Words {
        fn dispose(&self) {
            if let Some(label) = self.label.take() {
                label.unparent();
            }
        }
    }
    impl WidgetImpl for Words {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);
            let (label, signs) = (self.label.borrow(), self.signs.borrow());
            let Some(label) = label.as_ref().filter(|_| !signs.is_empty()) else {
                return;
            };
            let (x, y) = label.layout_offsets();
            let start = gtk::graphene::Point::new(x as f32, y as f32);
            if let Some(start) = label.compute_point(&*self.obj(), &start) {
                snapshot.save();
                snapshot.translate(&start);
                presentation::draw_signs(snapshot, &label.layout(), &signs);
                snapshot.restore();
            }
        }
    }

    #[derive(Default)]
    pub struct Picture {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub size: Cell<(i32, i32)>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Picture {
        const NAME: &'static str = "SanukitePicture";
        type Type = super::Picture;
        type Interfaces = (gdk::Paintable,);
    }
    impl ObjectImpl for Picture {}
    impl PaintableImpl for Picture {
        fn flags(&self) -> gdk::PaintableFlags {
            gdk::PaintableFlags::STATIC_CONTENTS
        }
        fn intrinsic_width(&self) -> i32 {
            self.size.get().0
        }
        fn intrinsic_height(&self) -> i32 {
            self.size.get().1
        }
        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            if let Some(texture) = &*self.texture.borrow() {
                texture.snapshot(snapshot, width, height);
            }
        }
    }
}

glib::wrapper! {
    /// A picture of a note with as many dots as the screen has at its size.
    pub struct Picture(ObjectSubclass<imp::Picture>) @implements gdk::Paintable;
}
impl Picture {
    pub fn new(texture: gdk::Texture, size: (i32, i32)) -> Self {
        let picture: Self = glib::Object::new();
        picture.imp().size.set(size);
        picture.imp().texture.replace(Some(texture));
        picture
    }
    /// Whether it has another size than before.
    pub fn resize(&self, size: (i32, i32)) -> bool {
        let changed = self.imp().size.replace(size) != size;
        if changed {
            self.invalidate_size();
        }
        changed
    }
}

glib::wrapper! {
    /// A label with pictures of formulas among its words.
    pub struct Words(ObjectSubclass<imp::Words>)
        @extends gtk::Widget,
        @implements gtk::Buildable, gtk::ConstraintTarget;
}
impl Words {
    pub fn new(label: &gtk::Label) -> Self {
        let words: Self = glib::Object::new();
        label.set_parent(&words);
        words.imp().label.replace(Some(label.clone()));
        words
    }
    pub fn label(&self) -> Option<gtk::Label> {
        self.imp().label.borrow().clone()
    }
    pub(crate) fn show(&self, markup: &str, signs: presentation::Signs) {
        if let Some(label) = &*self.imp().label.borrow() {
            label.set_attributes(Some(&presentation::sign_rooms(&signs)));
            label.set_markup(markup);
        }
        self.imp().signs.replace(signs);
        self.queue_draw();
    }
}

glib::wrapper! {
    pub struct Editor(ObjectSubclass<imp::Editor>)
        @extends sourceview5::View, gtk::TextView, gtk::Widget,
        @implements gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}
impl Editor {
    pub fn new(buffer: &sourceview5::Buffer) -> Self {
        glib::Object::builder().property("buffer", buffer).build()
    }
    pub fn draw_with(&self, painter: impl Fn(&gtk::Snapshot, bool) + 'static) {
        self.imp().painter.replace(Some(Box::new(painter)));
    }
}

/// What the text of a range has below it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Shape {
    /// A quote that begins here.
    Quote(f32),
    /// Code of whole lines, from here to the other edge.
    Block(f32),
    Code,
    /// Words that are marked as with a pen.
    Mark,
    /// The line below the properties of a note.
    Edge,
    Task(bool),
    Bullet,
    Rule,
}

/// Draws shapes on the snapshot of one frame, in the coordinates of the text.
pub(crate) struct Brush<'a> {
    pub view: &'a gtk::TextView,
    pub snapshot: &'a gtk::Snapshot,
    pub palette: look::Palette,
    pub size: f32,
}

fn rectangle(x: f32, y: f32, width: f32, height: f32) -> gtk::graphene::Rect {
    gtk::graphene::Rect::new(x, y, width, height)
}

impl Brush<'_> {
    fn fill(&self, area: gtk::graphene::Rect, radius: f32, color: &gdk::RGBA) {
        self.snapshot
            .push_rounded_clip(&gtk::gsk::RoundedRect::from_rect(area, radius));
        self.snapshot.append_color(color, &area);
        self.snapshot.pop();
    }
    fn faded(&self, color: &str, opacity: f32) -> gdk::RGBA {
        look::color(color).with_alpha(opacity)
    }
    /// The left edge and the width of the column that the lines of the note have.
    fn column(&self) -> (f32, f32) {
        let left = self.view.left_margin();
        let width = self.view.visible_rect().width() - left - self.view.right_margin();
        (left as f32, width.max(40) as f32)
    }
    /// The first and the last line of a range from edge to edge, cut some way outside the view.
    fn rows(&self, start: &gtk::TextIter, end: &gtk::TextIter) -> (f32, f32) {
        let (top, _) = self.view.line_yrange(start);
        let (last, height) = self.view.line_yrange(end);
        let seen = self.view.visible_rect();
        let top = top.max(seen.y() - 40);
        (
            top as f32,
            (last + height).min(seen.y() + seen.height() + 40) as f32,
        )
    }

    /// Puts the ground of selected text over some characters of one line.
    pub fn cover(&self, start: &gtk::TextIter, end: &gtk::TextIter, tints: &[gdk::RGBA]) {
        let (from, to) = (self.view.iter_location(start), self.view.iter_location(end));
        let area = rectangle(
            from.x() as f32,
            from.y() as f32,
            (to.x() - from.x()).max(1) as f32,
            from.height() as f32,
        );
        let ground = look::color(self.palette.canvas);
        let chosen = self.faded(self.palette.jade, 0.28);
        for color in [ground].iter().chain(tints).chain(&[chosen]) {
            self.snapshot.append_color(color, &area);
        }
    }

    pub fn draw(&self, shape: Shape, start: &gtk::TextIter, end: &gtk::TextIter) {
        let (left, width) = self.column();
        let ink = self.palette.ink;
        match shape {
            Shape::Quote(x) => {
                let (top, bottom) = self.rows(start, end);
                let bar = rectangle(x, top, 3.0, (bottom - top).max(0.0));
                self.fill(bar, 1.5, &self.faded(self.palette.jade, 0.45));
            }
            Shape::Block(x) => {
                let (top, bottom) = self.rows(start, end);
                let ground =
                    rectangle(x, top, (left + width - x).max(1.0), (bottom - top).max(0.0));
                self.fill(ground, 8.0, &self.faded(ink, 0.06));
            }
            Shape::Code | Shape::Mark => {
                let ground = match shape {
                    Shape::Code => self.faded(ink, 0.08),
                    _ => look::color(embed::marker(self.palette.dark())),
                };
                let radius = if shape == Shape::Code { 4.0 } else { 3.0 };
                let mut at = *start;
                for _ in 0..12 {
                    let mut next = at;
                    let more = self.view.forward_display_line(&mut next);
                    self.view.backward_display_line_start(&mut next);
                    let stop = if more && next > at && next < *end {
                        next
                    } else {
                        *end
                    };
                    let mut last = stop;
                    last.backward_char();
                    let (from, to) = (self.view.iter_location(&at), self.view.iter_location(&last));
                    let area = rectangle(
                        from.x() as f32 - 2.0,
                        from.y() as f32,
                        (to.x() + to.width() - from.x()) as f32 + 4.0,
                        from.height() as f32,
                    );
                    self.fill(area, radius, &ground);
                    at = stop;
                    if at >= *end {
                        break;
                    }
                }
            }
            Shape::Task(done) => {
                let at = self.view.iter_location(start);
                // The text after the box is larger than the characters that the box covers.
                let text = self.view.iter_location(end);
                let side = (self.size * 0.92).round();
                let y = text.y() as f32 + (text.height() as f32 - side) / 2.0;
                self.check(at.x() as f32 + 1.0, y.round(), side, done);
            }
            Shape::Bullet => {
                let at = self.view.iter_location(start);
                let dot = (self.size * 0.32).round().max(4.0);
                let area = rectangle(
                    at.x() as f32 + (at.width() as f32 - dot) / 2.0,
                    at.y() as f32 + (at.height() as f32 - dot) / 2.0,
                    dot,
                    dot,
                );
                self.fill(area, dot / 2.0, &look::color(self.palette.muted));
            }
            Shape::Edge => {
                let (_, bottom) = self.rows(start, end);
                self.snapshot.append_color(
                    &self.faded(self.palette.muted, 0.3),
                    &rectangle(left, bottom.round() - 1.0, width, 1.0),
                );
            }
            Shape::Rule => {
                let at = self.view.iter_location(start);
                let y = at.y() as f32 + at.height() as f32 / 2.0;
                self.snapshot.append_color(
                    &self.faded(self.palette.muted, 0.45),
                    &rectangle(left, y.round(), width, 1.0),
                );
            }
        }
    }

    fn check(&self, x: f32, y: f32, side: f32, done: bool) {
        let area = rectangle(x, y, side, side);
        let radius = side * 0.24;
        let jade = look::color(self.palette.jade);
        if !done {
            let edge = look::color(self.palette.field);
            self.snapshot.append_border(
                &gtk::gsk::RoundedRect::from_rect(area, radius),
                &[1.5; 4],
                &[edge; 4],
            );
            return;
        }
        self.fill(area, radius, &jade);
        let context = self.snapshot.append_cairo(&area);
        let tick = look::color(self.palette.canvas);
        context.set_source_rgb(tick.red().into(), tick.green().into(), tick.blue().into());
        context.set_line_width(f64::from(side) * 0.13);
        context.set_line_cap(gtk::cairo::LineCap::Round);
        context.set_line_join(gtk::cairo::LineJoin::Round);
        let at = |part: f32, from: f32| f64::from(from + side * part);
        context.move_to(at(0.25, x), at(0.53, y));
        context.line_to(at(0.43, x), at(0.71, y));
        context.line_to(at(0.76, x), at(0.32, y));
        let _ = context.stroke();
    }
}

use super::*;
use std::collections::HashSet;

#[derive(Deserialize)]
struct Node {
    path: String,
    label: String,
    x: f64,
    y: f64,
    degree: usize,
}

impl Node {
    fn point(&self, width: i32, height: i32) -> (f64, f64) {
        let position = |v: f64, size: i32| 32.0 + v.clamp(0.0, 1.0) * f64::from((size - 64).max(0));
        (position(self.x, width), position(self.y, height))
    }
}

#[derive(Deserialize)]
struct Edge {
    source: usize,
    target: usize,
}

#[derive(Deserialize, Default)]
struct Graph {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    truncated: bool,
}

/// How far apart the rings of unlinked notes are, and how many notes one has.
const RING: (f64, usize) = (0.075, 40);

impl Graph {
    /// Spreads the linked notes over the middle and puts the others around them.
    fn arrange(&mut self) {
        let (linked, alone): (Vec<usize>, Vec<usize>) =
            (0..self.nodes.len()).partition(|index| self.nodes[*index].degree > 0);
        let rings = if linked.is_empty() {
            0
        } else {
            alone.len().div_ceil(RING.1)
        };
        // The window is wider than high.
        const WIDE: f64 = 1.5;
        let count = linked.len();
        let mut places: Vec<(f64, f64)> = linked
            .iter()
            .enumerate()
            .map(|(order, index)| {
                let node = &self.nodes[*index];
                // Two notes at one place could not leave it.
                let turn = order as f64 * 2.4;
                (
                    node.x * WIDE + turn.cos() * 1e-3,
                    node.y + turn.sin() * 1e-3,
                )
            })
            .collect();
        let mut order = vec![usize::MAX; self.nodes.len()];
        for (place, index) in linked.iter().enumerate() {
            order[*index] = place;
        }
        let edges: Vec<_> = (self.edges.iter())
            .filter_map(|edge| Some((*order.get(edge.source)?, *order.get(edge.target)?)))
            .filter(|(a, b)| *a < count && *b < count && a != b)
            .collect();
        let near = (WIDE / count.max(1) as f64).sqrt() * 0.6;
        const STEPS: usize = 220;
        for step in 0..STEPS {
            let mut push = vec![(0., 0.); count];
            for a in 0..count {
                for b in 0..a {
                    let (x, y) = (places[a].0 - places[b].0, places[a].1 - places[b].1);
                    let far = (x * x + y * y).max(1e-6);
                    let force = near * near / far;
                    push[a] = (push[a].0 + x * force, push[a].1 + y * force);
                    push[b] = (push[b].0 - x * force, push[b].1 - y * force);
                }
                // Groups without a link between them do not drift away from each other.
                let (x, y) = (places[a].0 - WIDE / 2., places[a].1 - 0.5);
                push[a] = (push[a].0 - x * 1.2, push[a].1 - y * 1.2);
            }
            for (a, b) in &edges {
                let (x, y) = (places[*a].0 - places[*b].0, places[*a].1 - places[*b].1);
                let force = x.hypot(y) / near;
                push[*a] = (push[*a].0 - x * force, push[*a].1 - y * force);
                push[*b] = (push[*b].0 + x * force, push[*b].1 + y * force);
            }
            let most = 0.08 * (1. - step as f64 / STEPS as f64) + 0.002;
            for (place, (x, y)) in places.iter_mut().zip(push) {
                let length = x.hypot(y).max(1e-9);
                let step = (length * 0.2).min(most) / length;
                *place = (place.0 + x * step, place.1 + y * step);
            }
        }
        let bounds = |values: &mut dyn Iterator<Item = f64>| {
            values.fold((f64::MAX, f64::MIN), |(low, high), v| {
                (low.min(v), high.max(v))
            })
        };
        let (left, right) = bounds(&mut places.iter().map(|p| p.0));
        let (top, bottom) = bounds(&mut places.iter().map(|p| p.1));
        let edge = 0.04 + RING.0 * rings as f64 + if rings > 0 { 0.06 } else { 0. };
        let fit = |value: f64, low: f64, high: f64| {
            // One or two notes stay in the middle.
            let room = (1. - 2. * edge) * ((high - low) / 0.3).min(1.);
            0.5 + ((value - low) / (high - low).max(1e-9) - 0.5) * room
        };
        for (index, (x, y)) in linked.iter().zip(places) {
            let node = &mut self.nodes[*index];
            (node.x, node.y) = (fit(x, left, right), fit(y, top, bottom));
        }
        if linked.is_empty() {
            // Nothing but unlinked notes stands in rows.
            let across = (alone.len() as f64 * WIDE).sqrt().ceil().max(1.);
            let down = (alone.len() as f64 / across).ceil().max(1.);
            for (order, index) in alone.iter().enumerate() {
                let order = order as f64;
                let node = &mut self.nodes[*index];
                node.x = ((order % across) + 0.5) / across;
                node.y = ((order / across).floor() + 0.5) / down;
            }
            return;
        }
        for (ring, part) in alone.chunks(RING.1).enumerate() {
            let inset = RING.0 * ring as f64;
            let (wide, high) = ((1. - 2. * inset) * WIDE, 1. - 2. * inset);
            let whole = 2. * (wide + high);
            for (order, index) in part.iter().enumerate() {
                let way = (order as f64 + 0.5) / part.len() as f64 * whole;
                let (x, y) = if way < wide {
                    (way, 0.)
                } else if way < wide + high {
                    (wide, way - wide)
                } else if way < 2. * wide + high {
                    (2. * wide + high - way, high)
                } else {
                    (0., whole - way)
                };
                let node = &mut self.nodes[*index];
                (node.x, node.y) = (inset + x / WIDE, inset + y);
            }
        }
    }

    fn hit(&self, x: f64, y: f64, width: i32, height: i32) -> Option<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let (a, b) = node.point(width, height);
                let distance = (x - a).hypot(y - b);
                (distance <= 15.0).then_some((index, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn draw(
        &self,
        area: &gtk::DrawingArea,
        cr: &gtk::cairo::Context,
        current: &str,
        selected: Option<usize>,
    ) {
        let (width, height) = (area.width(), area.height());
        let color = area.style_context().color();
        let accent = area
            .style_context()
            .lookup_color("jade")
            .unwrap_or_else(|| gdk::RGBA::new(0.08, 0.58, 0.49, 1.0));
        let ink = |color: &gdk::RGBA, alpha| {
            cr.set_source_rgba(
                color.red().into(),
                color.green().into(),
                color.blue().into(),
                alpha,
            )
        };
        let mut adjacent = HashSet::new();
        for edge in &self.edges {
            let (Some(a), Some(b)) = (self.nodes.get(edge.source), self.nodes.get(edge.target))
            else {
                continue;
            };
            let (x, y) = a.point(width, height);
            let (u, v) = b.point(width, height);
            if selected == Some(edge.source) || selected == Some(edge.target) {
                adjacent.extend([edge.source, edge.target]);
                cr.set_line_width(2.0);
                ink(&accent, 0.85);
            } else {
                cr.set_line_width(1.0);
                ink(&color, if selected.is_some() { 0.10 } else { 0.5 });
            }
            cr.move_to(x, y);
            cr.line_to(u, v);
            let _ = cr.stroke();
        }
        let mut labels = vec![];
        // A name covers no other note.
        let mut occupied: Vec<(f64, f64, f64, f64)> = vec![];
        for (index, node) in self.nodes.iter().enumerate() {
            let (x, y) = node.point(width, height);
            let highlight = selected == Some(index) || node.path == current;
            let radius = match node.degree {
                0 => 3.0,
                degree => 4.0 + (degree as f64).sqrt().min(7.0),
            };
            occupied.push((x - radius, y - radius, x + radius, y + radius));
            if highlight {
                ink(&accent, 0.23);
                cr.arc(x, y, radius + 6.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
            let active = highlight || adjacent.contains(&index);
            if active {
                ink(&accent, 1.0);
            } else {
                let plain = if node.degree == 0 { 0.5 } else { 0.76 };
                ink(&color, if selected.is_some() { 0.32 } else { plain });
            }
            cr.arc(x, y, radius, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            if active || selected.is_none() {
                labels.push((
                    selected == Some(index),
                    highlight,
                    node.degree,
                    index,
                    (x, y),
                    radius,
                ));
            }
        }
        // Prefer the focused note, then the most connected notes when labels overlap.
        labels
            .sort_by_key(|&(hover, active, degree, ..)| std::cmp::Reverse((hover, active, degree)));
        for (_, _, _, index, (x, y), radius) in labels {
            let node = &self.nodes[index];
            // The one under the pointer also says where it is.
            let name = if selected == Some(index) {
                node.path.strip_suffix(".md").unwrap_or(&node.path)
            } else {
                &node.label
            };
            let text = area.create_pango_layout(Some(name));
            text.set_ellipsize(gtk::pango::EllipsizeMode::End);
            let widest = if selected == Some(index) { 320 } else { 150 };
            text.set_width(widest * gtk::pango::SCALE);
            let (w, h) = text.pixel_size();
            let (w, h) = (f64::from(w), f64::from(h));
            let middle = (x - w / 2.0).clamp(0.0, (f64::from(width) - w).max(0.0));
            let free = |x: f64, y: f64| {
                x >= 0.0
                    && x + w <= f64::from(width)
                    && y >= 0.0
                    && y + h <= f64::from(height)
                    && !occupied
                        .iter()
                        .any(|&(l, t, r, b)| x < r && x + w > l && y < b && y + h > t)
            };
            // Below the note, or else above it or beside it.
            let below = (middle, y + radius + 3.0);
            let places = [
                below,
                (middle, y - radius - 3.0 - h),
                (x + radius + 5.0, y - h / 2.0),
                (x - radius - 5.0 - w, y - h / 2.0),
            ];
            let place = places.into_iter().find(|(x, y)| free(*x, *y));
            // The one under the pointer always has its name.
            let place = place.or((selected == Some(index)).then_some(below));
            let Some((x, y)) = place else {
                continue;
            };
            occupied.push((x - 3.0, y, x + w + 3.0, y + h + 1.0));
            let snapshot = gtk::Snapshot::new();
            let quiet = node.degree == 0 && selected != Some(index) && node.path != current;
            let color = color.with_alpha(if quiet { 0.75 } else { 1.0 });
            snapshot.append_layout(&text, &color);
            if let Some(node) = snapshot.to_node() {
                let _ = cr.save();
                cr.translate(x, y);
                node.draw(cr);
                let _ = cr.restore();
            }
        }
    }
}

struct GraphWindow {
    dialog: gtk::Dialog,
    current: String,
    query: gtk::SearchEntry,
    local: gtk::CheckButton,
    orphans: gtk::CheckButton,
    depth: gtk::SpinButton,
    canvas: gtk::DrawingArea,
    list: gtk::ListBox,
    status: gtk::Label,
    graph: RefCell<Graph>,
    selected: Cell<Option<usize>>,
    chosen: Cell<Option<usize>>,
    revision: Cell<u64>,
}

impl GraphWindow {
    fn highlight(&self, index: Option<usize>) {
        if self.selected.replace(index) != index {
            self.canvas.set_cursor_from_name(index.map(|_| "pointer"));
            self.canvas.queue_draw();
        }
    }

    fn load(self: &Rc<Self>, ui: &Ui) {
        let revision = self.revision.get().wrapping_add(1);
        self.revision.set(revision);
        self.list.set_sensitive(false);
        self.canvas.set_sensitive(false);
        self.status.set_text(t("Searching…"));
        let mut args = json!({
            "query": self.query.text().as_str(),
            "limit": 150,
            "orphans": self.orphans.is_active(),
        });
        if self.local.is_active() {
            args["path"] = json!(self.current);
            args["depth"] = json!(self.depth.value_as_int());
        }
        let view = Rc::downgrade(self);
        ui.spawn(move |ui| async move {
            let result = ui
                .call("graph", args)
                .await
                .and_then(|r| Ok(serde_json::from_value::<Graph>(r)?));
            let result = match result {
                Ok(mut graph) => gio::spawn_blocking(move || {
                    graph.arrange();
                    graph
                })
                .await
                .map_err(|_| anyhow::anyhow!(t("Core process stopped."))),
                Err(error) => Err(error),
            };
            let Some(view) = view.upgrade().filter(|v| v.revision.get() == revision) else {
                return Ok(());
            };
            let graph = match result {
                Ok(graph) => graph,
                Err(e) => {
                    view.status.set_text(&e.to_string());
                    return Ok(());
                }
            };
            view.highlight(None);
            while let Some(row) = view.list.first_child() {
                view.list.remove(&row);
            }
            for node in &graph.nodes {
                let label = caption(explorer::note_title(&node.path));
                label.set_tooltip_text(Some(&node.path));
                label.set_margin_start(8);
                label.set_margin_end(8);
                label.set_margin_top(6);
                label.set_margin_bottom(6);
                view.list.append(&label);
                if let Some(row) = label.parent() {
                    speak_as(&row, explorer::note_title(&node.path));
                }
            }
            let message = if graph.nodes.is_empty() {
                t("No results").to_owned()
            } else if graph.truncated {
                tr!("Showing the first {0} notes", graph.nodes.len())
            } else {
                tr!(
                    "Notes: {0} · Links: {1}",
                    graph.nodes.len(),
                    graph.edges.len()
                )
            };
            view.status.set_text(&message);
            view.graph.replace(graph);
            view.canvas.set_sensitive(true);
            view.list.set_sensitive(true);
            if !view.query.text().trim().is_empty() {
                // Enter opens the note that stands first among those with the words.
                let words = open::words(&view.query.text());
                let fits = |index: i32| {
                    let graph = view.graph.borrow();
                    let node = graph.nodes.get(index as usize);
                    node.is_some_and(|node| open::has_all(&open::key(&node.path), &words)) as u8
                };
                open::choose_best(&view.list, fits);
            }
            view.canvas.queue_draw();
            Ok(())
        });
    }
}

impl Ui {
    pub async fn show_graph(&self) -> Result<()> {
        let current = {
            let page = self.page.borrow();
            if page.version.is_empty() {
                String::new()
            } else {
                page.path.clone()
            }
        };
        let body = gtk::Box::new(Vertical, 8);
        let controls = gtk::Box::new(Horizontal, 8);
        let query = named(gtk::SearchEntry::new(), t("Search notes"));
        query.set_placeholder_text(Some(t("Search notes")));
        query.set_hexpand(true);
        controls.append(&query);
        let local = gtk::CheckButton::with_label(t("Current note"));
        local.set_sensitive(!current.is_empty());
        let depth = named(gtk::SpinButton::with_range(1.0, 3.0, 1.0), t("Depth"));
        depth.set_tooltip_text(Some(t("Depth")));
        depth.set_visible(false);
        let orphans = gtk::CheckButton::with_label(t("Unlinked notes"));
        orphans.set_active(true);
        controls.append(&local);
        controls.append(&depth);
        controls.append(&orphans);
        let smaller = button("−", t("Zoom out"));
        let fit = named(gtk::Button::with_label("100%"), t("Fit graph"));
        let larger = button("+", t("Zoom in"));
        smaller.set_sensitive(false);
        for b in [&smaller, &fit, &larger] {
            controls.append(b)
        }
        body.append(&controls);
        let area = gtk::Box::new(Horizontal, 8);
        let canvas = named(gtk::DrawingArea::new(), t("Graph"));
        let viewport = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&canvas)
            .build();
        area.append(&viewport);
        let list = named(gtk::ListBox::new(), t("Notes"));
        let names = gtk::ScrolledWindow::builder()
            .width_request(205)
            .child(&list)
            .build();
        area.append(&names);
        body.append(&area);
        let status = caption("");
        body.append(&status);
        let dialog = self.dialog(t("Graph"), &body);
        commands::dismiss_filter(&dialog, &query);
        open::steer(&query, &list);
        dialog.set_default_size(960, 650);
        dialog.add_button(t("Close"), gtk::ResponseType::Close);
        let view = Rc::new(GraphWindow {
            dialog,
            current,
            query,
            local,
            depth,
            orphans,
            canvas,
            list,
            status,
            graph: Default::default(),
            selected: Default::default(),
            chosen: Default::default(),
            revision: Default::default(),
        });
        let weak = Rc::downgrade(&view);
        let ui = self.clone();
        let update = move || {
            if let Some(view) = weak.upgrade() {
                view.depth.set_visible(view.local.is_active());
                view.orphans.set_visible(!view.local.is_active());
                view.load(&ui);
            }
        };
        let refresh = update.clone();
        view.query.connect_search_changed(move |_| refresh());
        for toggle in [&view.local, &view.orphans] {
            let refresh = update.clone();
            toggle.connect_toggled(move |_| refresh());
        }
        let refresh = update.clone();
        view.depth.connect_value_changed(move |_| refresh());
        let scale = Rc::new(Cell::new(100));
        for (control, delta) in [(&smaller, -25), (&fit, 0), (&larger, 25)] {
            let scale = scale.clone();
            let (minus, reset, plus) = (smaller.downgrade(), fit.downgrade(), larger.downgrade());
            let viewport = viewport.clone();
            let canvas = view.canvas.clone();
            control.connect_clicked(move |_| {
                let zoom = if delta == 0 {
                    100
                } else {
                    (scale.get() + delta).clamp(100, 400)
                };
                scale.set(zoom);
                if let (Some(minus), Some(reset), Some(plus)) =
                    (minus.upgrade(), reset.upgrade(), plus.upgrade())
                {
                    minus.set_sensitive(zoom > 100);
                    reset.set_label(&format!("{zoom}%"));
                    plus.set_sensitive(zoom < 400);
                }
                let x = viewport.hadjustment();
                let y = viewport.vadjustment();
                let width = (x.page_size() * f64::from(zoom) / 100.0) as i32;
                let height = (y.page_size() * f64::from(zoom) / 100.0) as i32;
                let center = |a: &gtk::Adjustment, size: i32| {
                    (a.value() + a.page_size() * 0.5) * f64::from(size) / a.upper().max(1.0)
                        - a.page_size() * 0.5
                };
                let (cx, cy) = (center(&x, width), center(&y, height));
                canvas.set_content_width(if zoom == 100 { 0 } else { width });
                canvas.set_content_height(if zoom == 100 { 0 } else { height });
                let pending = Cell::new(true);
                canvas.add_tick_callback(move |_, _| {
                    if pending.replace(false) {
                        return glib::ControlFlow::Continue;
                    }
                    x.set_value(cx);
                    y.set_value(cy);
                    glib::ControlFlow::Break
                });
            });
        }
        let weak = Rc::downgrade(&view);
        view.canvas.set_draw_func(move |area, cr, _, _| {
            if let Some(view) = weak.upgrade() {
                view.graph
                    .borrow()
                    .draw(area, cr, &view.current, view.selected.get());
            }
        });
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(&view);
        motion.connect_motion(move |_, x, y| {
            if let Some(view) = weak.upgrade() {
                let hit = view
                    .graph
                    .borrow()
                    .hit(x, y, view.canvas.width(), view.canvas.height());
                view.highlight(hit);
            }
        });
        let weak = Rc::downgrade(&view);
        motion.connect_leave(move |_| {
            if let Some(view) = weak.upgrade() {
                view.highlight(None);
            }
        });
        view.canvas.add_controller(motion);
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let weak = Rc::downgrade(&view);
        click.connect_released(move |_, _, x, y| {
            if let Some(view) = weak.upgrade()
                && let Some(index) =
                    view.graph
                        .borrow()
                        .hit(x, y, view.canvas.width(), view.canvas.height())
            {
                view.chosen.set(Some(index));
                view.dialog.response(gtk::ResponseType::Accept);
            }
        });
        view.canvas.add_controller(click);
        let weak = Rc::downgrade(&view);
        view.list.connect_row_selected(move |_, row| {
            if let Some(view) = weak.upgrade() {
                view.highlight(row.map(|r| r.index() as usize));
            }
        });
        let weak = Rc::downgrade(&view);
        view.list.connect_row_activated(move |_, row| {
            if let Some(view) = weak.upgrade() {
                view.chosen.set(Some(row.index() as usize));
                view.dialog.response(gtk::ResponseType::Accept);
            }
        });
        update();
        let accepted = view.dialog.run_future().await == gtk::ResponseType::Accept;
        let selected = view
            .chosen
            .get()
            .and_then(|i| view.graph.borrow().nodes.get(i).map(|n| n.path.clone()));
        view.dialog.close();
        if let Some(path) = selected.filter(|_| accepted) {
            self.navigate(&path, "", None).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlinked_notes_stand_around_the_linked_ones() {
        let nodes: Vec<_> = (0..60)
            .map(|n| {
                let degree = if n < 12 { 2 } else { 0 };
                json!({"path":format!("{n}.md"),"label":"","x":0.5,"y":0.5,"degree":degree})
            })
            .collect();
        let edges: Vec<_> = (0..12)
            .map(|n| json!({"source":n,"target":(n + 1) % 12}))
            .collect();
        let graph = json!({"nodes":nodes,"edges":edges,"truncated":false});
        let mut graph: Graph = serde_json::from_value(graph).unwrap();
        graph.arrange();
        let edge = |node: &Node| node.x.min(node.y).min(1. - node.x).min(1. - node.y);
        assert!(graph.nodes[..12].iter().all(|node| edge(node) > 0.2));
        assert!(graph.nodes[12..].iter().all(|node| edge(node) < 0.1));
        for (index, a) in graph.nodes[..12].iter().enumerate() {
            for b in &graph.nodes[..index] {
                assert!((a.x - b.x).hypot(a.y - b.y) > 0.04);
            }
        }
    }

    #[test]
    fn hit_test_tracks_zoom_and_chooses_the_nearest_node() {
        let graph: Graph = serde_json::from_value(json!({
            "nodes":[
                {"path":"A.md","label":"A","x":0.49,"y":0.5,"degree":1},
                {"path":"B.md","label":"B","x":0.5,"y":0.5,"degree":1}
            ], "edges":[{"source":0,"target":1}], "truncated":false
        }))
        .unwrap();
        assert_eq!(graph.hit(300.0, 200.0, 600, 400), Some(1));
        assert_eq!(graph.hit(600.0, 400.0, 1200, 800), Some(1));
        assert_eq!(graph.hit(300.0, 200.0, 1200, 800), None);
    }
}

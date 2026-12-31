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

impl Graph {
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
        for (index, node) in self.nodes.iter().enumerate() {
            let (x, y) = node.point(width, height);
            let highlight = selected == Some(index) || node.path == current;
            let radius = 4.0 + (node.degree as f64).sqrt().min(7.0);
            if highlight {
                ink(&accent, 0.23);
                cr.arc(x, y, radius + 6.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
            let active = highlight || adjacent.contains(&index);
            if active {
                ink(&accent, 1.0);
            } else {
                ink(&color, if selected.is_some() { 0.32 } else { 0.76 });
            }
            cr.arc(x, y, radius, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            if active || selected.is_none() {
                labels.push((
                    selected == Some(index),
                    highlight,
                    node.degree,
                    index,
                    x,
                    y + radius + 3.0,
                ));
            }
        }
        // Prefer the focused note, then the most connected notes when labels overlap.
        labels
            .sort_by_key(|&(hover, active, degree, ..)| std::cmp::Reverse((hover, active, degree)));
        let mut occupied = Vec::new();
        for (_, _, _, index, x, y) in labels {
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
            let x = (x - w / 2.0).clamp(0.0, (f64::from(width) - w).max(0.0));
            if occupied
                .iter()
                .any(|&(l, t, r, b)| x < r && x + w > l && y < b && y + h > t)
            {
                continue;
            }
            occupied.push((x - 3.0, y, x + w + 3.0, y + h + 1.0));
            let snapshot = gtk::Snapshot::new();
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

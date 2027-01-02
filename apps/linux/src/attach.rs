//! Files and pictures that become attachments of a note: chosen, dropped or pasted.
use super::*;
use base64::Engine;

const LARGEST: u64 = 50 * 1024 * 1024;

/// What a file outside the vault or a picture on the clipboard has to say.
enum Source {
    File(PathBuf),
    Picture(gdk::Texture),
}

/// The place in the text that is nearest to a point, also beside a line and below the last one.
pub(crate) fn nearest(view: &impl IsA<gtk::TextView>, x: i32, y: i32) -> gtk::TextIter {
    use glib::translate::{ToGlibPtr, ToGlibPtrMut};
    let mut place = view.as_ref().buffer().start_iter();
    let mut after = 0;
    // The safe function keeps the place for itself where there is no letter under the point.
    unsafe {
        gtk::ffi::gtk_text_view_get_iter_at_position(
            view.as_ref().to_glib_none().0,
            place.to_glib_none_mut().0,
            &mut after,
            x,
            y,
        );
    }
    place.forward_chars(after);
    place
}

impl Ui {
    pub fn wire_attachments(&self) {
        let ui = self.clone();
        self.edit.connect_paste_clipboard(move |view| {
            let formats = view.clipboard().formats();
            let files = formats.contains_type(gdk::FileList::static_type());
            let words = formats.contains_type(glib::Type::STRING);
            let picture = formats.contains_type(gdk::Texture::static_type()) && !words;
            if ui.plain_paste.get() {
                return;
            }
            if !files && !picture {
                // A spreadsheet also offers a picture of what was copied. Its table says more.
                if let Some(kind) = paste::page(&formats)
                    && ui.preferences.borrow().paste_markdown
                    && ui.can_edit()
                {
                    view.stop_signal_emission_by_name("paste-clipboard");
                    ui.paste_page(kind);
                }
                return;
            }
            view.stop_signal_emission_by_name("paste-clipboard");
            if !ui.can_edit() {
                return;
            }
            ui.transition(move |ui| async move {
                let clipboard = ui.edit.clipboard();
                let sources = if files {
                    let value = clipboard
                        .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                        .await?;
                    let files = value.get::<gdk::FileList>()?.files();
                    let paths = files.iter().filter_map(gio::File::path);
                    paths.map(Source::File).collect()
                } else {
                    let picture = clipboard.read_texture_future().await?;
                    picture.into_iter().map(Source::Picture).collect()
                };
                ui.attach(sources).await
            });
        });

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        // The text view would write the address of the file into the note.
        drop.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        drop.connect_drop(move |_, value, x, y| {
            let Ok(list) = value.get::<gdk::FileList>() else {
                return false;
            };
            if !ui.can_edit() {
                return false;
            }
            ui.text().place_cursor(&ui.drop_place(x, y));
            let files = list.files();
            let paths = files.iter().filter_map(gio::File::path);
            let sources = paths.map(Source::File).collect();
            ui.transition(move |ui| async move { ui.attach(sources).await });
            true
        });
        self.edit.add_controller(drop);
    }

    /// Where something goes that is dropped on the text: to the place of the mark that the text
    /// shows meanwhile, and beside a link, never into it.
    pub fn drop_place(&self, x: f64, y: f64) -> gtk::TextIter {
        let (x, y) = (x as i32, y as i32);
        let (left, top) = (self.edit).window_to_buffer_coords(gtk::TextWindowType::Widget, x, y);
        let place = nearest(&self.edit, left, top);
        // The text view never learns that the drop is over, and would leave its mark there.
        if let Some(mark) = self.text().mark("gtk_drag_target") {
            mark.set_visible(false);
        }
        let at = place.offset();
        let around = self.link_around(at);
        // What is drawn has no letters under the pointer. In a table it is the end of a cell.
        if let Some(block) = self.block_at(x, y)
            && around.is_none_or(|(_, end)| end != block)
        {
            return self.text().iter_at_offset(block);
        }
        match around {
            Some((start, end)) if at - start < end - at => self.text().iter_at_offset(start),
            Some((_, end)) => self.text().iter_at_offset(end),
            None => place,
        }
    }

    pub async fn attach_chosen(&self) -> Result<()> {
        match self.choose(false).await {
            Some(file) => self.attach(vec![Source::File(file)]).await,
            None => Ok(()),
        }
    }

    /// Copies each into the folder for attachments and shows it at the caret. A file that is in
    /// the vault already is only linked.
    async fn attach(&self, sources: Vec<Source>) -> Result<()> {
        let mut links = vec![];
        let mut refused = vec![];
        for source in sources {
            let name = match &source {
                Source::File(file) => {
                    (file.file_name()).map(|name| name.to_string_lossy().into_owned())
                }
                Source::Picture(_) => None,
            };
            match self.attach_one(source).await {
                Ok(link) => links.push(link),
                Err(error) => refused.push(match name {
                    Some(name) => format!("{name}: {error}"),
                    None => error.to_string(),
                }),
            }
        }
        if !links.is_empty() {
            self.insert_links(&links.join("\n"));
        }
        if !refused.is_empty() {
            self.inform(&refused.join("\n"));
        }
        Ok(())
    }

    async fn attach_one(&self, source: Source) -> Result<String> {
        if let Source::File(file) = &source
            && let Ok(inside) = file.strip_prefix(self.root())
        {
            let path = inside.to_string_lossy().into_owned();
            return Ok(if path.ends_with(".md") {
                explorer::wiki_link(&path)
            } else {
                format!("![[{path}]]")
            });
        }
        let name = match &source {
            Source::File(file) => {
                let name = file.file_name().context(t("Missing file name."))?;
                name.to_string_lossy().into_owned()
            }
            Source::Picture(_) => {
                let now = glib::DateTime::now_local()?;
                tr!("Picture {0}.png", now.format("%Y-%m-%d %H%M%S")?)
            }
        };
        ensure!(
            !name.to_lowercase().ends_with(".md"),
            t("Copy a note into the folder of the vault to open it here.")
        );
        let body = gio::spawn_blocking(move || -> Result<String> {
            let bytes = match source {
                Source::File(file) => {
                    ensure!(file.is_file(), t("Folders cannot be attached."));
                    ensure!(
                        file.metadata()?.len() <= LARGEST,
                        t("Files must be 50 MiB or smaller.")
                    );
                    std::fs::read(file)?
                }
                Source::Picture(picture) => picture.save_to_png_bytes().to_vec(),
            };
            Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
        })
        .await
        .map_err(|_| anyhow::anyhow!(t("Could not read the attachment.")))??;
        let note = self.page.borrow().path.clone();
        let place = self.config.borrow().attachment_path(&note, &name);
        let request = json!({"path":place,"base64":body,"number":true});
        let saved = self.call("attach", request).await?;
        let path = saved["path"].as_str().unwrap_or(&place);
        Ok(format!("![[{path}]]"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    #[ignore = "Requires a GTK display"]
    fn a_drop_goes_to_the_line_beside_the_pointer() {
        let view = gtk::TextView::new();
        view.buffer().set_text("first\n\nthird\n");
        let window = gtk::Window::builder()
            .child(&view)
            .default_width(400)
            .default_height(300)
            .build();
        window.present();
        let start = std::time::Instant::now();
        while view.width() < 400 && start.elapsed() < Duration::from_secs(5) {
            glib::MainContext::default().iteration(false);
        }
        let middle = |line| {
            let at = view.iter_location(&view.buffer().iter_at_line(line).unwrap());
            at.y() + at.height() / 2
        };
        for (x, y, place) in [
            (300, middle(0), 5),
            (300, middle(1), 6),
            (0, middle(2), 7),
            (300, middle(2), 12),
            (300, 290, 13),
        ] {
            assert_eq!(nearest(&view, x, y).offset(), place, "{x} {y}");
        }
        window.destroy();
    }
}

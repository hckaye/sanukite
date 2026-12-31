//! Files and pictures that become attachments of a note: chosen, dropped or pasted.
use super::*;
use base64::Engine;

const LARGEST: u64 = 50 * 1024 * 1024;

/// What a file outside the vault or a picture on the clipboard has to say.
enum Source {
    File(PathBuf),
    Picture(gdk::Texture),
}

impl Ui {
    pub fn wire_attachments(&self) {
        let ui = self.clone();
        self.edit.connect_paste_clipboard(move |view| {
            let formats = view.clipboard().formats();
            let files = formats.contains_type(gdk::FileList::static_type());
            let words = formats.contains_type(glib::Type::STRING);
            let picture = formats.contains_type(gdk::Texture::static_type()) && !words;
            if !files && !picture {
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
            let (x, y) =
                ui.edit
                    .window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let end = ui.text().end_iter();
            let place = ui.edit.iter_at_location(x, y).unwrap_or(end);
            ui.text().place_cursor(&place);
            let files = list.files();
            let paths = files.iter().filter_map(gio::File::path);
            let sources = paths.map(Source::File).collect();
            ui.transition(move |ui| async move { ui.attach(sources).await });
            true
        });
        self.edit.add_controller(drop);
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
        let mut problem = None;
        for source in sources {
            match self.attach_one(source).await {
                Ok(link) => links.push(link),
                Err(error) => problem = Some(error),
            }
        }
        if !links.is_empty() {
            self.replace_selection(&links.join("\n"));
        }
        problem.map_or(Ok(()), Err)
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

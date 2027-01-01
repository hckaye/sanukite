use super::*;
use gtk::cairo;

/// The icons of the window, drawn as lines on a square of 24 units. They look the same on every
/// system: no icon theme and no font decides about them, and each takes the color of the text
/// around it. The letters are those of SVG paths with absolute coordinates, and also `O x y r`
/// for a circle, `D x y r` for a filled one and `R x y width height radius` for a box.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Icon {
    Sidebar,
    Outline,
    Back,
    Forward,
    Up,
    Down,
    More,
    Focus,
    NewNote,
    NewFolder,
    Settings,
    Commands,
    Changes,
    Note,
    App,
    Star,
    Unfold,
    Fold,
    Format,
    Task,
    Link,
    Attach,
    Picture,
    Sound,
    Film,
    Document,
    Close,
    Check,
    Pin,
    Spark,
    Info,
    Warning,
    Reset,
    Reload,
    Words,
    View,
}

impl Icon {
    #[cfg(test)]
    const ALL: [Icon; 36] = [
        Icon::Sidebar,
        Icon::Outline,
        Icon::Back,
        Icon::Forward,
        Icon::Up,
        Icon::Down,
        Icon::More,
        Icon::Focus,
        Icon::NewNote,
        Icon::NewFolder,
        Icon::Settings,
        Icon::Commands,
        Icon::Changes,
        Icon::Note,
        Icon::App,
        Icon::Star,
        Icon::Unfold,
        Icon::Fold,
        Icon::Format,
        Icon::Task,
        Icon::Link,
        Icon::Attach,
        Icon::Picture,
        Icon::Sound,
        Icon::Film,
        Icon::Document,
        Icon::Close,
        Icon::Check,
        Icon::Pin,
        Icon::Spark,
        Icon::Info,
        Icon::Warning,
        Icon::Reset,
        Icon::Reload,
        Icon::Words,
        Icon::View,
    ];
    fn path(self) -> &'static str {
        match self {
            Icon::Sidebar => "R 3.5 4.5 17 15 3 M 9.5 4.5 L 9.5 19.5",
            Icon::Outline => "R 3.5 4.5 17 15 3 M 14.5 4.5 L 14.5 19.5",
            Icon::Back => "M 19 12 L 5 12 M 11 6 L 5 12 L 11 18",
            Icon::Forward => "M 5 12 L 19 12 M 13 6 L 19 12 L 13 18",
            Icon::Up => "M 12 19 L 12 5 M 6 11 L 12 5 L 18 11",
            Icon::Down => "M 12 5 L 12 19 M 6 13 L 12 19 L 18 13",
            Icon::More => "D 5.5 12 1.5 D 12 12 1.5 D 18.5 12 1.5",
            Icon::Focus => {
                "M 4.5 9 L 4.5 6.5 C 4.5 5.4 5.4 4.5 6.5 4.5 L 9 4.5 \
                 M 15 4.5 L 17.5 4.5 C 18.6 4.5 19.5 5.4 19.5 6.5 L 19.5 9 \
                 M 19.5 15 L 19.5 17.5 C 19.5 18.6 18.6 19.5 17.5 19.5 L 15 19.5 \
                 M 9 19.5 L 6.5 19.5 C 5.4 19.5 4.5 18.6 4.5 17.5 L 4.5 15"
            }
            Icon::NewNote => {
                "M 11 5 L 7 5 C 5.3 5 4 6.3 4 8 L 4 17 C 4 18.7 5.3 20 7 20 L 16 20 \
                 C 17.7 20 19 18.7 19 17 L 19 13 \
                 M 17.6 3.9 L 20.1 6.4 L 12.4 14.1 L 9.3 14.7 L 9.9 11.6 Z"
            }
            Icon::NewFolder => {
                "M 3.5 7.5 C 3.5 6.1 4.4 5 5.8 5 L 9.4 5 L 11.6 7.5 L 18.2 7.5 \
                 C 19.6 7.5 20.5 8.6 20.5 10 L 20.5 16.5 C 20.5 17.9 19.6 19 18.2 19 L 5.8 19 \
                 C 4.4 19 3.5 17.9 3.5 16.5 Z M 12 10.6 L 12 15.9 M 9.35 13.25 L 14.65 13.25"
            }
            Icon::Settings => {
                "M 4 8 L 12.6 8 O 15 8 2.4 M 17.4 8 L 20 8 \
                 M 4 16 L 6.6 16 O 9 16 2.4 M 11.4 16 L 20 16"
            }
            Icon::Commands => "M 5 7 L 10 12 L 5 17 M 12.5 17 L 19 17",
            Icon::Changes => {
                "R 5 3.5 14 17 3 M 12 7 L 12 12 M 9.5 9.5 L 14.5 9.5 M 9.5 16 L 14.5 16"
            }
            Icon::Note => {
                "M 13.5 3.5 L 8 3.5 C 6.6 3.5 5.5 4.6 5.5 6 L 5.5 18 C 5.5 19.4 6.6 20.5 8 20.5 \
                 L 16 20.5 C 17.4 20.5 18.5 19.4 18.5 18 L 18.5 8.5 Z \
                 M 13.5 3.5 L 13.5 8.5 L 18.5 8.5"
            }
            Icon::App => {
                "R 3.5 4.5 17 15 3 M 3.5 9 L 20.5 9 M 10 12 L 8 14 L 10 16 M 14 12 L 16 14 L 14 16"
            }
            Icon::Star => {
                "M 12 3.8 L 14.5 9 L 20.2 9.7 L 16 13.6 L 17.1 19.3 L 12 16.5 L 6.9 19.3 \
                 L 8 13.6 L 3.8 9.7 L 9.5 9 Z"
            }
            Icon::Unfold => "M 7 10 L 12 15 L 17 10",
            Icon::Fold => "M 10 7 L 15 12 L 10 17",
            Icon::Format => {
                "M 8 12 L 13.6 12 C 15.8 12 17.4 13.4 17.4 15.5 C 17.4 17.6 15.8 19 13.6 19 \
                 L 8 19 L 8 5 L 12.9 5 C 15 5 16.4 6.4 16.4 8.5 C 16.4 10.6 15 12 12.9 12"
            }
            Icon::Task => "R 4.5 4.5 15 15 3.5 M 8.4 12.2 L 11 14.8 L 15.7 9.5",
            Icon::Link => {
                "M 11 7.5 L 13.4 5.1 C 14.9 3.6 17.3 3.6 18.9 5.1 C 20.4 6.7 20.4 9.1 18.9 10.6 \
                 L 16.5 13 M 13 16.5 L 10.6 18.9 C 9.1 20.4 6.7 20.4 5.1 18.9 \
                 C 3.6 17.3 3.6 14.9 5.1 13.4 L 7.5 11 M 9.5 14.5 L 14.5 9.5"
            }
            Icon::Attach => {
                "M 19 11 L 11.6 18.4 C 9.8 20.2 7 20.2 5.3 18.5 C 3.6 16.8 3.6 14 5.4 12.2 \
                 L 12.9 4.7 C 14.1 3.5 16 3.5 17.1 4.7 C 18.3 5.9 18.3 7.7 17.1 8.9 \
                 L 9.8 16.2 C 9.2 16.8 8.3 16.8 7.7 16.2 C 7.1 15.6 7.1 14.7 7.7 14.1 L 14 7.8"
            }
            Icon::Picture => {
                "R 3.5 5 17 14 3 O 8.6 9.8 1.5 M 4.6 17.6 L 10 13 L 13 15.6 L 16 12.8 L 20 16.6"
            }
            Icon::Sound => {
                "M 9.4 17.2 L 9.4 6.2 L 18.6 4.4 L 18.6 15.4 O 7 17.2 2.4 O 16.2 15.4 2.4"
            }
            Icon::Film => "R 3.5 5 17 14 3 M 10.2 9 L 15 12 L 10.2 15 Z",
            Icon::Document => {
                "M 13.5 3.5 L 8 3.5 C 6.6 3.5 5.5 4.6 5.5 6 L 5.5 18 C 5.5 19.4 6.6 20.5 8 20.5 \
                 L 16 20.5 C 17.4 20.5 18.5 19.4 18.5 18 L 18.5 8.5 Z \
                 M 13.5 3.5 L 13.5 8.5 L 18.5 8.5 M 8.8 12.6 L 15.2 12.6 M 8.8 16 L 13 16"
            }
            Icon::Close => "M 7 7 L 17 17 M 17 7 L 7 17",
            Icon::Pin => {
                "M 8.5 4.5 L 15.5 4.5 M 10 4.5 L 10 11 L 7 14.5 L 17 14.5 L 14 11 L 14 4.5 M 12 14.5 L 12 20"
            }
            Icon::Check => "M 5.5 12.5 L 10 17 L 18.5 7.5",
            Icon::Spark => {
                "M 12 3.8 C 12.6 8.5 15.5 11.4 20.2 12 C 15.5 12.6 12.6 15.5 12 20.2 \
                 C 11.4 15.5 8.5 12.6 3.8 12 C 8.5 11.4 11.4 8.5 12 3.8 Z"
            }
            Icon::Info => "O 12 12 8.2 M 12 11.4 L 12 16 D 12 8.2 1.1",
            Icon::Warning => {
                "M 10.4 5 C 11.1 3.8 12.9 3.8 13.6 5 L 20.3 17 C 21 18.2 20.1 19.7 18.7 19.7 \
                 L 5.3 19.7 C 3.9 19.7 3 18.2 3.7 17 Z M 12 9.5 L 12 13.6 D 12 16.5 1.1"
            }
            Icon::Reset => {
                "M 9 5 L 4.5 9.5 L 9 14 M 4.5 9.5 L 14 9.5 C 17 9.5 19.5 11.6 19.5 14.5 C 19.5 17.4 17 19.5 14 19.5 L 10 19.5"
            }
            Icon::Reload => {
                "M 19.5 12 C 19.5 16.1 16.1 19.5 12 19.5 C 7.9 19.5 4.5 16.1 4.5 12 \
                 C 4.5 7.9 7.9 4.5 12 4.5 C 14.6 4.5 16.6 5.7 18 7.3 L 19.5 9 M 19.5 4.6 L 19.5 9 L 15.1 9"
            }
            Icon::Words => {
                "M 4 6 L 4 18 M 20 6 L 20 18 M 7.5 12 L 16.5 12 M 10 9.5 L 7.5 12 L 10 14.5 M 14 9.5 L 16.5 12 L 14 14.5"
            }
            Icon::View => {
                "M 2.8 12 C 5 8 8.2 6 12 6 C 15.8 6 19 8 21.2 12 C 19 16 15.8 18 12 18 \
                 C 8.2 18 5 16 2.8 12 Z O 12 12 2.7"
            }
        }
    }
}

fn trace(context: &cairo::Context, path: &str) -> Result<(), cairo::Error> {
    context.set_line_width(1.8);
    context.set_line_cap(cairo::LineCap::Round);
    context.set_line_join(cairo::LineJoin::Round);
    let mut words = path.split_ascii_whitespace();
    let mut dots = vec![];
    while let Some(letter) = words.next() {
        let mut next = || words.next().and_then(|n| n.parse().ok()).unwrap_or(0.0);
        match letter {
            "M" => context.move_to(next(), next()),
            "L" => context.line_to(next(), next()),
            "C" => context.curve_to(next(), next(), next(), next(), next(), next()),
            "O" => {
                let (x, y, r) = (next(), next(), next());
                context.new_sub_path();
                context.arc(x, y, r, 0.0, std::f64::consts::TAU);
            }
            "D" => dots.push((next(), next(), next())),
            "R" => {
                let (x, y, w, h, r) = (next(), next(), next(), next(), next());
                let (left, right, top, bottom) = (x + r, x + w - r, y + r, y + h - r);
                context.new_sub_path();
                for (i, (x, y)) in [(right, top), (right, bottom), (left, bottom), (left, top)]
                    .into_iter()
                    .enumerate()
                {
                    let from = (i as f64 - 1.0) * std::f64::consts::FRAC_PI_2;
                    context.arc(x, y, r, from, from + std::f64::consts::FRAC_PI_2);
                }
                context.close_path();
            }
            _ => context.close_path(),
        }
    }
    context.stroke()?;
    for (x, y, r) in dots {
        context.arc(x, y, r, 0.0, std::f64::consts::TAU);
        context.fill()?;
    }
    Ok(())
}

pub(crate) fn icon(icon: Icon) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        // The control around the icon carries the name.
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    size_icon(&area, 18);
    show_icon(&area, icon);
    area
}

thread_local! {
    /// The icons and their usual sizes, for when the system shows its text in another size.
    static SIZES: RefCell<Vec<(glib::WeakRef<gtk::DrawingArea>, i32)>> = RefCell::default();
}

/// Makes an icon as large as the text beside it.
pub(crate) fn size_icon(area: &gtk::DrawingArea, side: i32) {
    fit_icon(area, side);
    SIZES.with_borrow_mut(|known| {
        if known.len() == known.capacity() {
            known.retain(|(other, _)| other.upgrade().is_some());
        }
        known.retain(|(other, _)| other.upgrade().as_ref() != Some(area));
        known.push((area.downgrade(), side));
    });
}
fn fit_icon(area: &gtk::DrawingArea, side: i32) {
    let side = (f64::from(side) * settings::text_scale()).round() as i32;
    area.set_content_width(side);
    area.set_content_height(side);
}
pub(crate) fn fit_icons() {
    SIZES.with_borrow(|known| {
        for (area, side) in known {
            if let Some(area) = area.upgrade() {
                fit_icon(&area, *side);
            }
        }
    });
}

pub(crate) fn show_icon(area: &gtk::DrawingArea, icon: Icon) {
    area.set_draw_func(move |area, context, width, height| {
        let color = area.style_context().color();
        let side = f64::from(width.min(height));
        context.translate(
            (f64::from(width) - side) / 2.0,
            (f64::from(height) - side) / 2.0,
        );
        context.scale(side / 24.0, side / 24.0);
        context.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
        let _ = trace(context, icon.path());
    });
}

/// A button that shows an icon alone. `tip` is the name of the command, then its key after a gap.
pub(crate) fn icon_button(shown: Icon, tip: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .child(&icon(shown))
        .tooltip_text(tip)
        .build();
    button.add_css_class("flat");
    button.add_css_class("icon");
    button.set_focus_on_click(false);
    speak_as(&button, tip.split("   ").next().unwrap_or(tip));
    button
}

/// A menu button that shows an icon alone. The keyboard is on the button inside, so that one
/// has the name.
pub(crate) fn icon_menu(shown: Icon, name: &str, menu: &gio::Menu) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .menu_model(menu)
        .tooltip_text(name)
        .build();
    button.set_child(Some(&icon(shown)));
    if let Some(toggle) = button.first_child() {
        speak_as(&toggle, name);
    }
    hide_tip_with_menu(&button);
    button.add_css_class("flat");
    button.add_css_class("icon");
    button
}

/// The tooltip of an open menu would lie on the first of its items.
pub(crate) fn hide_tip_with_menu(button: &gtk::MenuButton) {
    if let Some(toggle) = button.first_child().and_downcast::<gtk::ToggleButton>() {
        // A click leaves the keyboard in the text.
        toggle.set_focus_on_click(false);
        let button = button.downgrade();
        toggle.connect_toggled(move |toggle| {
            if let Some(button) = button.upgrade() {
                button.set_has_tooltip(!toggle.is_active());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    #[ignore = "Requires a GTK display"]
    fn icons_grow_with_the_text_of_the_system() {
        let area = icon(Icon::ALL[0]);
        let settings = gtk::Settings::default().unwrap();
        let before = settings.gtk_xft_dpi();
        let chosen = settings::Preferences::default();
        for (dots, side) in [(96, 18), (192, 36), (144, 27)] {
            settings.set_gtk_xft_dpi(dots * 1024);
            fit_icons();
            assert_eq!((area.content_width(), area.content_height()), (side, side));
            assert_eq!(
                chosen.shown_size(),
                (17. * f64::from(dots) / 96_f64).round() as i32
            );
            assert_eq!(chosen.size(), 17);
        }
        settings.set_gtk_xft_dpi(before);
        fit_icons();
    }

    #[test]
    fn every_icon_draws_something_inside_its_square() {
        for icon in Icon::ALL {
            let mut words = icon.path().split_whitespace();
            assert!(words.all(|word| "MLCODRZ".contains(word) || word.parse::<f64>().is_ok()));
            let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 48, 48).unwrap();
            {
                let context = cairo::Context::new(&surface).unwrap();
                context.scale(2.0, 2.0);
                trace(&context, icon.path()).unwrap();
            }
            let data = surface.data().unwrap();
            let inked = |x: usize, y: usize| data[(y * 48 + x) * 4 + 3] > 0;
            assert!((0..48 * 48).filter(|i| inked(i % 48, i / 48)).count() > 40);
            assert!(
                (0..48).all(|i| !inked(i, 0) && !inked(i, 47) && !inked(0, i) && !inked(47, i))
            );
        }
    }
}

//! The colors of the window, the same as on the other clients, and what decides between the
//! light and the dark ones.
use super::*;

/// The names are those that style.css uses, behind an @.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Palette {
    pub canvas: &'static str,
    pub panel: &'static str,
    pub rule: &'static str,
    pub ink: &'static str,
    pub muted: &'static str,
    pub jade: &'static str,
    pub tint: &'static str,
    pub field: &'static str,
    pub danger: &'static str,
    pub warning: &'static str,
    pub notice: &'static str,
}

pub(crate) const LIGHT: Palette = Palette {
    canvas: "#FFFEFC",
    panel: "#F7F6F2",
    rule: "#ECE9E4",
    ink: "#1F2322",
    muted: "#665E5C",
    jade: "#057253",
    tint: "#DDF3EA",
    field: "#8C8682",
    danger: "#B3261E",
    warning: "#7A4F01",
    notice: "#FFF1CE",
};
pub(crate) const DARK: Palette = Palette {
    canvas: "#1A1E21",
    panel: "#20262A",
    rule: "#333B3F",
    ink: "#E6EBE9",
    muted: "#B1BBB8",
    jade: "#7AE0BA",
    tint: "#26433A",
    field: "#75817D",
    danger: "#FFB4AB",
    warning: "#F5D48B",
    notice: "#3A2F17",
};
// For the high contrast setting of the desktop: nothing is muted and every edge is drawn.
const LIGHT_CONTRAST: Palette = Palette {
    canvas: "#FFFFFF",
    panel: "#FFFFFF",
    rule: "#1F2322",
    ink: "#000000",
    muted: "#1F2322",
    jade: "#00432F",
    field: "#000000",
    danger: "#7A0B05",
    warning: "#4A2F00",
    ..LIGHT
};
const DARK_CONTRAST: Palette = Palette {
    canvas: "#000000",
    panel: "#000000",
    rule: "#E6EBE9",
    ink: "#FFFFFF",
    muted: "#E6EBE9",
    jade: "#A1F3CD",
    field: "#FFFFFF",
    danger: "#FFD9D5",
    warning: "#FFE9B8",
    ..DARK
};

impl Palette {
    pub fn dark(&self) -> bool {
        *self == DARK || *self == DARK_CONTRAST
    }
    pub fn choose(dark: bool, contrast: bool) -> Self {
        match (dark, contrast) {
            (false, false) => LIGHT,
            (true, false) => DARK,
            (false, true) => LIGHT_CONTRAST,
            (true, true) => DARK_CONTRAST,
        }
    }
    pub fn css(&self) -> String {
        [
            ("canvas", self.canvas),
            ("panel", self.panel),
            ("rule", self.rule),
            ("ink", self.ink),
            ("muted", self.muted),
            ("jade", self.jade),
            ("tint", self.tint),
            ("field", self.field),
            ("danger", self.danger),
            ("warning", self.warning),
            ("notice", self.notice),
        ]
        .iter()
        .map(|(name, value)| format!("@define-color {name} {value};\n"))
        .collect()
    }
}

pub(crate) fn color(value: &str) -> gdk::RGBA {
    gdk::RGBA::parse(value).unwrap_or(gdk::RGBA::BLACK)
}

/// The appearance that someone chose for the whole desktop.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Desktop {
    pub dark: bool,
    pub contrast: bool,
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";

impl Desktop {
    fn with(mut self, key: &str, value: &glib::Variant) -> Self {
        // Some values come inside another variant.
        let value = value.as_variant().unwrap_or_else(|| value.clone());
        match (key, value.get::<u32>()) {
            ("color-scheme", Some(scheme)) => self.dark = scheme == 1,
            ("contrast", Some(level)) => self.contrast = level == 1,
            _ => {}
        }
        self
    }
}

impl Ui {
    /// Asks the desktop for its light or dark setting, and follows it from then on. GTK does
    /// not do this by itself. Without the service that answers, the theme of GTK decides.
    pub async fn follow_desktop(&self) -> Result<()> {
        let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else {
            return Ok(());
        };
        let ui = self.clone();
        #[allow(deprecated)]
        bus.signal_subscribe(
            Some(PORTAL),
            Some(SETTINGS),
            Some("SettingChanged"),
            Some(PORTAL_PATH),
            Some(APPEARANCE),
            gio::DBusSignalFlags::NONE,
            move |_, _, _, _, _, values| {
                if let Some(key) = values.child_value(1).get::<String>() {
                    ui.desktop_changed(ui.desktop.get().with(&key, &values.child_value(2)));
                }
            },
        );
        let question = (vec![APPEARANCE],).to_variant();
        let Ok(answer) = bus
            .call_future(
                Some(PORTAL),
                PORTAL_PATH,
                SETTINGS,
                "ReadAll",
                Some(&question),
                None,
                gio::DBusCallFlags::NONE,
                3000,
            )
            .await
        else {
            return Ok(());
        };
        let mut found = Desktop::default();
        for group in answer.child_value(0).iter() {
            for entry in group.child_value(1).iter() {
                if let Some(key) = entry.child_value(0).get::<String>() {
                    found = found.with(&key, &entry.child_value(1));
                }
            }
        }
        self.desktop_changed(found);
        Ok(())
    }
    fn desktop_changed(&self, desktop: Desktop) {
        if self.desktop.replace(desktop) != desktop {
            self.preferences.borrow_mut().desktop = desktop;
            self.apply_preferences();
            let _ = Session::save_preferences(self.preferences.borrow().clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(value: &str) -> f32 {
        let color = color(value);
        let part = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(color.red()) + 0.7152 * part(color.green()) + 0.0722 * part(color.blue())
    }
    fn contrast(a: &str, b: &str) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_and_edges_stand_out_from_their_background() {
        for palette in [LIGHT, DARK, LIGHT_CONTRAST, DARK_CONTRAST] {
            for back in [palette.canvas, palette.panel] {
                for text in [
                    palette.ink,
                    palette.muted,
                    palette.jade,
                    palette.danger,
                    palette.warning,
                ] {
                    assert!(contrast(text, back) >= 4.5, "{text} on {back}");
                }
                assert!(
                    contrast(palette.field, back) >= 3.0,
                    "{} on {back}",
                    palette.field
                );
            }
            assert!(contrast(palette.warning, palette.notice) >= 4.5);
            assert!(contrast(palette.muted, palette.tint) >= 4.5);
            assert!(contrast(palette.canvas, palette.jade) >= 4.5);
            assert!(contrast(palette.jade, palette.tint) >= 4.5);
            assert!(contrast(palette.ink, palette.tint) >= 4.5);
        }
    }

    /// What a colour looks like that is laid over another one.
    fn over(top: &str, below: &str, opacity: f32) -> String {
        let (top, below) = (color(top), color(below));
        let mix = |a: f32, b: f32| ((a * opacity + b * (1.0 - opacity)) * 255.0).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}",
            mix(top.red(), below.red()),
            mix(top.green(), below.green()),
            mix(top.blue(), below.blue())
        )
    }

    #[test]
    fn code_and_callouts_can_be_read_on_their_ground() {
        for (palette, dark) in [
            (LIGHT, false),
            (DARK, true),
            (LIGHT_CONTRAST, false),
            (DARK_CONTRAST, true),
        ] {
            let of = |light, night| if dark { night } else { light };
            let block = over(palette.ink, palette.canvas, 0.06);
            for (name, light, night) in presentation::CODE {
                assert!(contrast(of(light, night), &block) >= 4.5, "{name}");
            }
            for (name, light, night) in presentation::CALLOUTS {
                let tone = of(light, night);
                let ground = over(tone, palette.canvas, 0.1);
                assert!(contrast(tone, &ground) >= 4.5, "{name}");
                assert!(contrast(palette.ink, &ground) >= 4.5, "{name}");
            }
            // Selected text, the lines of a graph and a scroll bar.
            let chosen = over(palette.jade, palette.canvas, 0.28);
            assert!(contrast(palette.ink, &chosen) >= 4.5);
            let line = over(palette.ink, palette.canvas, 0.5);
            assert!(contrast(&line, palette.canvas) >= 3.0);
        }
    }

    // The sidebar has the same colours in both themes. Its ground, that of a row below the pointer
    // and that of a chosen one, each with what stands on it.
    #[test]
    fn the_sidebar_stands_out_and_the_style_has_no_other_colours() {
        let text = ["#dbe9e5", "#a4b9b4"];
        let pairs = [
            ("#182322", &text[..], &["#6d827c", "#a1f3cd"][..]),
            ("#22332f", &text[..], &["#6d827c", "#a1f3cd"]),
            ("#31524a", &["#ffffff", "#dbe9e5"], &["#a4b9b4", "#a1f3cd"]),
            ("#a1f3cd", &["#132421"], &[]),
            ("#c0f8de", &["#132421"], &[]),
        ];
        for (back, texts, marks) in pairs {
            for text in texts {
                assert!(contrast(text, back) >= 4.5, "{text} on {back}");
            }
            for mark in marks {
                assert!(contrast(mark, back) >= 3.0, "{mark} on {back}");
            }
        }
        for part in include_str!("style.css").split('#').skip(1) {
            let value = format!("#{}", &part[..6]);
            let known = pairs.iter().any(|(back, texts, marks)| {
                *back == value || texts.contains(&&*value) || marks.contains(&&*value)
            });
            assert!(known, "{value} has no pair here");
        }
    }
}

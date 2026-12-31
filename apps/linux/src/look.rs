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
            assert!(contrast(palette.jade, palette.tint) >= 4.5);
            assert!(contrast(palette.ink, palette.tint) >= 4.5);
        }
    }
}

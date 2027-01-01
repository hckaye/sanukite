//! English source strings double as message IDs. Only the client for this
//! platform is bundled. Core errors use the caller's locale, including on
//! threads shared by multiple windows.
use crate::{Result, Value, bail};
use std::{
    cell::Cell,
    collections::HashMap,
    fmt::{Display, Write},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

const CORE: &str = include_str!("../locales/core.json");
#[cfg(target_os = "linux")]
const CLIENT: &str = include_str!("../locales/linux.json");
#[cfg(target_os = "windows")]
const CLIENT: &str = include_str!("../locales/windows.json");
#[cfg(target_os = "android")]
const CLIENT: &str = include_str!("../locales/android.json");
#[cfg(target_vendor = "apple")]
const CLIENT: &str = include_str!("../locales/apple.json");
#[cfg(not(any(
    target_os = "linux",
    target_os = "windows",
    target_os = "android",
    target_vendor = "apple"
)))]
const CLIENT: &str = "{}";

// Calls without a language retain the original command-line behaviour.
static JAPANESE: AtomicBool = AtomicBool::new(true);
thread_local! { static REQUEST: Cell<Option<bool>> = const { Cell::new(None) }; }

fn japanese(language: &str) -> bool {
    language
        .split(['-', '_', '.'])
        .next()
        .is_some_and(|part| part.eq_ignore_ascii_case("ja"))
}

pub fn set_language(language: &str) {
    JAPANESE.store(japanese(language), Ordering::Relaxed);
}

pub(crate) fn with_language<T>(request: &Value, run: impl FnOnce() -> T) -> T {
    let Some(locale) = request["language"].as_str() else {
        return run();
    };
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            REQUEST.set(self.0);
        }
    }
    let _restore = Restore(REQUEST.replace(Some(japanese(locale))));
    run()
}

pub(crate) fn use_japanese() -> bool {
    REQUEST
        .get()
        .unwrap_or_else(|| JAPANESE.load(Ordering::Relaxed))
}

pub(crate) fn messages(request: &Value) -> Result<Value> {
    if !matches!(
        request["platform"].as_str(),
        Some("apple" | "android" | "windows" | "linux")
    ) {
        bail!("Unknown client platform");
    }
    Ok(serde_json::from_str(if use_japanese() {
        CLIENT
    } else {
        "{}"
    })?)
}

static TRANSLATIONS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    #[allow(unused_mut)]
    let mut strings: HashMap<String, String> = serde_json::from_str(CORE).expect("core messages");
    #[cfg(target_os = "linux")]
    strings.extend(serde_json::from_str::<HashMap<String, String>>(CLIENT).expect("GTK messages"));
    strings
});

/// What a text that is shown is called in the other language, for a search that knows both. Texts
/// with the same translation all count.
pub fn other_words(shown: &str) -> String {
    let japanese = use_japanese();
    let other = |(english, translated): (&'static String, &'static String)| {
        let (from, to) = if japanese {
            (translated, english)
        } else {
            (english, translated)
        };
        (from == shown).then_some(to.as_str())
    };
    let mut words: Vec<_> = TRANSLATIONS.iter().filter_map(other).collect();
    words.sort_unstable();
    words.join(" ")
}

pub fn t(message: &'static str) -> &'static str {
    if use_japanese()
        && let Some(value) = TRANSLATIONS.get(message)
    {
        value
    } else {
        message
    }
}

/// Only scan the format string. Braces typed by the user stay literal.
pub fn render(message: &'static str, values: &[&dyn Display]) -> String {
    let mut rest = t(message);
    let mut result = String::with_capacity(rest.len());
    while let Some((left, right)) = rest.split_once('{') {
        result.push_str(left);
        if let Some((index, suffix)) = right.split_once('}')
            && let Ok(index) = index.parse::<usize>()
            && let Some(value) = values.get(index)
        {
            let _ = write!(result, "{value}");
            rest = suffix;
        } else {
            result.push('{');
            rest = right;
        }
    }
    result.push_str(rest);
    result
}

#[macro_export]
macro_rules! tr {
    ($text:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::render($text, &[$(&$arg as &dyn ::std::fmt::Display),*])
    };
}

pub(crate) fn localize(error: anyhow::Error) -> anyhow::Error {
    use sanukite_providers::Error as Provider;
    use sanukite_transport::Error as Server;
    let message = if let Some(provider) = error.downcast_ref::<Provider>() {
        match provider {
            Provider::Invalid => t("Invalid sync settings or credentials.").to_owned(),
            Provider::Unauthorized => t("Sign in again.").to_owned(),
            Provider::Conflict => t("The remote file changed. Refresh the comparison.").to_owned(),
            Provider::Manual => t("Save a copy to avoid overwriting the remote file.").to_owned(),
            Provider::Incomplete => t("Incomplete response from the sync service.").to_owned(),
            Provider::Retry(seconds) => tr!("Try again in {0} seconds.", seconds),
            Provider::TooLarge => t("Attachment too large.").to_owned(),
            Provider::Network => t("Cannot reach the sync service.").to_owned(),
            Provider::Http(code) => tr!("Sync failed (HTTP {0}).", code),
        }
    } else if let Some(server) = error.downcast_ref::<Server>() {
        match server {
            Server::Invalid => t("Invalid invitation or credentials.").to_owned(),
            Server::Protocol => t("Invalid response from Sanukite Server.").to_owned(),
            Server::Unauthorized => {
                t("The device was revoked or the invitation expired.").to_owned()
            }
            Server::Conflict(seq) => tr!("The server has a newer version ({0}).", seq),
            Server::Http(code) => tr!("Sync failed (HTTP {0}).", code),
            Server::Connection => t("Cannot connect to Sanukite Server.").to_owned(),
            Server::Certificate => t("The certificate of Sanukite Server cannot be verified. Check the address and pair again if the server was set up anew.").to_owned(),
            Server::TooLarge => t("Attachments cannot exceed 50 MiB.").to_owned(),
        }
    } else {
        return error;
    };
    error.context(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn localized_messages_keep_every_argument() {
        let argument = regex::Regex::new(r"\{[0-9]+\}").unwrap();
        let arguments = |text: &str| {
            let mut found = argument
                .find_iter(text)
                .map(|m| m.as_str().to_owned())
                .collect::<Vec<_>>();
            found.sort();
            found
        };
        for catalog in [
            CORE,
            include_str!("../locales/apple.json"),
            include_str!("../locales/android.json"),
            include_str!("../locales/linux.json"),
            include_str!("../locales/windows.json"),
        ] {
            let messages: HashMap<String, String> = serde_json::from_str(catalog).unwrap();
            for (key, translation) in messages {
                assert!(!translation.trim().is_empty(), "{key}");
                assert_eq!(arguments(&key), arguments(&translation), "{key}");
            }
        }
    }

    #[test]
    fn every_client_says_the_same_thing_with_the_same_words() {
        let mut known: HashMap<String, (&str, String)> = HashMap::new();
        for (name, catalog) in [
            ("core", CORE),
            ("apple", include_str!("../locales/apple.json")),
            ("android", include_str!("../locales/android.json")),
            ("linux", include_str!("../locales/linux.json")),
            ("windows", include_str!("../locales/windows.json")),
        ] {
            let messages: HashMap<String, String> = serde_json::from_str(catalog).unwrap();
            for (key, translation) in messages {
                // A sentence is one in both languages, so messages can follow each other.
                if key.ends_with('.') && !key.ends_with("..") {
                    assert!(translation.ends_with(['。', '…', '.']), "{name}: {key}");
                }
                let (other, first) = known
                    .entry(key.clone())
                    .or_insert_with(|| (name, translation.clone()));
                assert_eq!(*first, translation, "{key} on {other} and {name}");
            }
        }
    }

    #[test]
    fn messages_do_not_need_a_vault_or_change_other_requests() {
        let call = |language: &str| {
            crate::execute(&json!({
                "op":"messages","platform":"windows","language":language
            }))
            .unwrap()
        };
        assert_eq!(call("en"), json!({}));
        assert_eq!(
            call("ja-JP"),
            serde_json::from_str::<Value>(CLIENT).unwrap()
        );
        let message = |language: &str| {
            crate::execute(&json!({"language":language}))
                .unwrap_err()
                .to_string()
        };
        assert_eq!(message("en"), "Missing field: op");
        assert!(message("ja").contains("入力"));
        assert_eq!(message("fr"), "Missing field: op");
        assert_eq!(render("{1}{0}", &[&"A", &"{0}"]), "{0}A");
    }

    #[test]
    fn a_shown_text_knows_its_words_in_the_other_language() {
        let of = |language: &str, text: &str| {
            with_language(&json!({"language":language}), || other_words(text))
        };
        let key = "There is no space left.";
        let shown = with_language(&json!({"language":"ja"}), || t(key));
        assert_eq!(of("en", key), shown);
        assert_eq!(of("ja", shown), key);
        assert_eq!(of("ja", "どこにもない言葉"), "");
    }
}

//! Interface text from the Fluent files in `locales/`, built into the binary.
//!
//! The language is process-wide so that any module, background tasks
//! included, can format text with [`t!`] without carrying it around;
//! changing it takes effect on the next frame.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource};
use unic_langid::LanguageIdentifier;

use crate::prefs::Language;

/// One file per area of the app, the same names in every language.
macro_rules! locale_files {
    ($($name:literal),+ $(,)?) => {
        const PT_BR: &[(&str, &str)] = &[$(($name, include_str!(concat!("../locales/pt-BR/", $name, ".ftl")))),+];
        const EN: &[(&str, &str)] = &[$(($name, include_str!(concat!("../locales/en/", $name, ".ftl")))),+];
    };
}

locale_files!("app", "settings", "catalog", "sftp", "terminal", "vnc", "mcp");

/// The languages the interface is written in, without `Language::System`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    PtBr = 0,
    En = 1,
}

static CURRENT: AtomicU8 = AtomicU8::new(Locale::PtBr as u8);

static BUNDLES: LazyLock<[FluentBundle<FluentResource>; 2]> =
    LazyLock::new(|| [bundle("pt-BR", PT_BR), bundle("en", EN)]);

fn bundle(tag: &str, files: &[(&str, &str)]) -> FluentBundle<FluentResource> {
    let id: LanguageIdentifier = tag.parse().expect("locale tags are valid");
    let mut bundle = FluentBundle::new_concurrent(vec![id]);
    // The Unicode isolation marks Fluent puts around arguments show up as
    // boxes in egui.
    bundle.set_use_isolating(false);
    for (name, source) in files {
        let resource = FluentResource::try_new(source.to_string())
            .unwrap_or_else(|(_, errors)| panic!("locales/{tag}/{name}.ftl: {errors:?}"));
        bundle.add_resource(resource).unwrap_or_else(|errors| panic!("locales/{tag}/{name}.ftl: {errors:?}"));
    }
    bundle
}

impl Locale {
    /// Portuguese for any Portuguese system locale, English otherwise.
    pub fn from_tag(tag: &str) -> Self {
        let language = tag.split(['-', '_', '.']).next().unwrap_or_default();
        if language.eq_ignore_ascii_case("pt") { Locale::PtBr } else { Locale::En }
    }

    pub fn of(language: Language) -> Self {
        match language {
            Language::PtBr => Locale::PtBr,
            Language::En => Locale::En,
            // The tests check Portuguese text and share the process-wide
            // locale, so the language of the machine running them stays out.
            #[cfg(test)]
            Language::System => Locale::PtBr,
            #[cfg(not(test))]
            Language::System => sys_locale::get_locale().map_or(Locale::PtBr, |tag| Self::from_tag(&tag)),
        }
    }
}

pub fn set_locale(locale: Locale) {
    CURRENT.store(locale as u8, Ordering::Relaxed);
}

pub fn locale() -> Locale {
    if CURRENT.load(Ordering::Relaxed) == Locale::En as u8 { Locale::En } else { Locale::PtBr }
}

/// The message `key` in the current language; a missing key shows itself,
/// which the tests rule out.
pub fn text(key: &str, args: Option<&FluentArgs>) -> String {
    text_in(locale(), key, args)
}

/// [`text`] in a given language, whatever the current one is.
pub fn text_in(locale: Locale, key: &str, args: Option<&FluentArgs>) -> String {
    let bundle = &BUNDLES[locale as usize];
    let Some(pattern) = bundle.get_message(key).and_then(|message| message.value()) else {
        return key.to_string();
    };
    let mut errors = Vec::new();
    bundle.format_pattern(pattern, args, &mut errors).into_owned()
}

/// `t!("key")` or `t!("key", name = value, ...)`; values are anything
/// Fluent takes: strings and numbers.
macro_rules! t {
    ($key:literal) => {
        $crate::i18n::text($key, None)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = fluent_bundle::FluentArgs::new();
        $(args.set(stringify!($name), $value);)+
        $crate::i18n::text($key, Some(&args))
    }};
}
pub(crate) use t;

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use super::*;

    /// Keys of one `.ftl` file and the variables each message uses. The
    /// files only hold plain messages, so a line parser is enough.
    fn messages(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut messages = BTreeMap::new();
        let mut current: Option<String> = None;
        for line in source.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let body = match line.split_once(" =") {
                Some((key, rest)) if !line.starts_with(' ') => {
                    current = Some(key.to_string());
                    messages.insert(key.to_string(), BTreeSet::new());
                    rest
                }
                _ => line,
            };
            let key = current.as_ref().expect("continuation lines follow a key");
            let variables = messages.get_mut(key).expect("key was inserted");
            for part in body.split('$').skip(1) {
                let name: String =
                    part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                variables.insert(name);
            }
        }
        messages
    }

    #[test]
    fn both_languages_have_the_same_messages_and_variables() {
        for ((name, pt), (_, en)) in PT_BR.iter().zip(EN) {
            let (pt, en) = (messages(pt), messages(en));
            let pt_keys: BTreeSet<_> = pt.keys().collect();
            let en_keys: BTreeSet<_> = en.keys().collect();
            assert_eq!(
                pt_keys.difference(&en_keys).collect::<Vec<_>>(),
                Vec::<&&String>::new(),
                "{name}.ftl: only in pt-BR"
            );
            assert_eq!(
                en_keys.difference(&pt_keys).collect::<Vec<_>>(),
                Vec::<&&String>::new(),
                "{name}.ftl: only in en"
            );
            for (key, variables) in &pt {
                assert_eq!(variables, &en[key], "{name}.ftl: variables of {key}");
            }
        }
        // Parsing every file is part of building the bundles.
        assert_eq!(BUNDLES.len(), 2);
    }

    fn sources() -> Vec<(String, String)> {
        fn walk(dir: &Path, found: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    found.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        let mut found = Vec::new();
        walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        found
    }

    /// The code before its test module.
    fn without_tests(source: &str) -> &str {
        source.find("#[cfg(test)]").map_or(source, |end| &source[..end])
    }

    /// String literals of a line of code with the code before each one,
    /// comments left out.
    fn literals(line: &str) -> Vec<(String, String)> {
        let code = line.trim_start();
        if code.starts_with("//") {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut before = String::new();
        let mut chars = code.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '/' && chars.peek() == Some(&'/') {
                break;
            }
            // Char literals such as '"' are not strings.
            if c == '"' && !before.ends_with('\'') {
                let mut literal = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        _ => literal.push(c),
                    }
                }
                found.push((before.clone(), literal));
            }
            before.push(c);
        }
        found
    }

    /// `literal` without its `{placeholders}`.
    fn without_placeholders(literal: &str) -> String {
        let mut text = String::new();
        let mut depth = 0;
        for c in literal.chars() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ if depth == 0 => text.push(c),
                _ => {}
            }
        }
        text
    }

    /// Keys of the `t!` calls in `source`; `format!(` does not count.
    fn keys_used(source: &str) -> Vec<&str> {
        let mut keys = Vec::new();
        let mut rest = source;
        while let Some(start) = rest.find("t!(\"") {
            let before = rest[..start].chars().next_back();
            let after = &rest[start + 4..];
            if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                keys.push(after.split('"').next().unwrap());
            }
            rest = after;
        }
        keys
    }

    #[test]
    fn every_key_in_the_code_exists() {
        let known: BTreeSet<String> =
            PT_BR.iter().flat_map(|(_, source)| messages(source).into_keys()).collect();
        let mut missing = Vec::new();
        for (path, source) in sources() {
            // Fluent keys and SVG path data.
            if path.ends_with("i18n.rs") || path.ends_with("icons.rs") {
                continue;
            }
            for key in keys_used(&source) {
                if !known.contains(key) {
                    missing.push(format!("{path}: {key}"));
                }
            }
        }
        assert!(missing.is_empty(), "keys missing from the .ftl files: {missing:#?}");
    }

    /// Text meant for people has accents or several words; identifiers,
    /// paths, formats and panic messages for developers do not reach the
    /// screen.
    #[test]
    fn no_visible_text_outside_fluent() {
        // Panics, file parse errors that join the parser's own English
        // message, and the reasons of lint and `must_use` attributes.
        const DEVELOPER_ONLY: [&str; 6] =
            [".expect(", "panic!(", "unreachable!(", "Error::custom(", "reason = ", "must_use = "];
        // Widget ids are never shown.
        const IDS: [&str; 6] =
            ["from_id_salt(", "Id::new(", "Id::unique(", "Grid::new(", "Panel::", "id.with("];
        // A single word given straight to a widget is shown as it is.
        const WIDGETS: [&str; 21] = [
            ".button(",
            "components::button(",
            "components::primary(",
            "components::ghost(",
            "components::tab(",
            "nav_item(",
            ".small_button(",
            "Button::new(",
            ".label(",
            ".heading(",
            ".strong(",
            ".weak(",
            "colored_label(",
            "on_hover_text(",
            "hint_text(",
            "selectable_label(",
            "selectable_value(",
            "radio_value(",
            "checkbox(",
            "toggle_value(",
            "RichText::new(",
        ];
        // Protocol, product and theme names.
        const SAME_IN_EVERY_LANGUAGE: [&str; 11] = [
            "Trinect",
            // The commit a team sync writes, read in git, not in the app.
            "Update the team catalog from Trinect",
            // A group of the desktop entry files read on Linux.
            "[Desktop Entry]",
            "SFTP",
            "VNC",
            "SSH",
            "Ctrl+Alt+Del",
            "1:1",
            "Nord",
            "Solarized Dark",
            "Gruvbox Dark",
        ];
        let mut found = Vec::new();
        for (path, source) in sources() {
            // Fluent keys and SVG path data.
            if path.ends_with("i18n.rs") || path.ends_with("icons.rs") {
                continue;
            }
            for (number, line) in without_tests(&source).lines().enumerate() {
                // Commands run on a server, marked `// shell` at the end.
                if DEVELOPER_ONLY.iter().any(|call| line.contains(call))
                    || line.trim_end().ends_with("// shell")
                {
                    continue;
                }
                let keys = keys_used(line);
                let widget = WIDGETS.iter().any(|call| line.contains(call));
                for (before, literal) in literals(line) {
                    let is_id = IDS.iter().any(|call| {
                        before.rsplit_once(call).is_some_and(|(_, arguments)| !arguments.contains(')'))
                    });
                    if is_id
                        || keys.contains(&literal.as_str())
                        || SAME_IN_EVERY_LANGUAGE.contains(&literal.as_str())
                    {
                        continue;
                    }
                    let text = without_placeholders(&literal);
                    let accented = text.chars().any(|c| c.is_alphabetic() && !c.is_ascii());
                    let words = text
                        .split_whitespace()
                        .filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() >= 2)
                        .count();
                    let on_widget = widget && text.chars().any(char::is_alphabetic);
                    if accented || words >= 2 || on_widget {
                        found.push(format!("{path}:{}: {literal:?}", number + 1));
                    }
                }
            }
        }
        assert!(found.is_empty(), "text outside Fluent: {found:#?}");
    }

    #[test]
    fn import_notice_counts_added_and_updated_apart() {
        let notice = |locale, added: usize, updated: usize| {
            let mut args = FluentArgs::new();
            args.set("added", added);
            args.set("updated", updated);
            let from = text_in(locale, "import-from-csv", None);
            args.set("from", from);
            text_in(locale, "import-applied", Some(&args)).replace(['\u{2068}', '\u{2069}'], "")
        };
        assert_eq!(notice(Locale::PtBr, 2, 0), "2 conexões importadas da planilha CSV.");
        assert_eq!(notice(Locale::PtBr, 1, 1), "1 conexão importada e 1 atualizada da planilha CSV.");
        assert_eq!(
            notice(Locale::En, 0, 3),
            "0 connections imported and 3 updated from the CSV spreadsheet."
        );
    }

    #[test]
    fn system_locale_picks_portuguese_or_english() {
        assert_eq!(Locale::from_tag("pt-BR"), Locale::PtBr);
        assert_eq!(Locale::from_tag("pt_PT.UTF-8"), Locale::PtBr);
        assert_eq!(Locale::from_tag("en-US"), Locale::En);
        assert_eq!(Locale::from_tag("de"), Locale::En);
    }
}

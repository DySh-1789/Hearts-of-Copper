use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource};
use unic_langid::LanguageIdentifier;

use crate::DataError;

/// Supported UI and content locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Locale {
    #[default]
    En,
    Ru,
}

impl Locale {
    pub fn code(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Ru => "ru",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Locale::En => Locale::Ru,
            Locale::Ru => Locale::En,
        }
    }
}

/// Thin wrapper around `fluent-bundle` with Russian and English bundles.
pub struct Localizer {
    active: Locale,
    en: FluentBundle<FluentResource>,
    ru: FluentBundle<FluentResource>,
}

impl Localizer {
    /// Builds a localizer from raw Fluent (`.ftl`) source texts.
    pub fn from_ftl_sources(en_ftl: &str, ru_ftl: &str) -> Result<Self, DataError> {
        Ok(Self {
            active: Locale::En,
            en: build_bundle("en", en_ftl)?,
            ru: build_bundle("ru", ru_ftl)?,
        })
    }

    /// Loads the built-in default English and Russian string tables.
    pub fn with_defaults() -> Result<Self, DataError> {
        Self::from_ftl_sources(
            include_str!("../../../assets/localization/en/main.ftl"),
            include_str!("../../../assets/localization/ru/main.ftl"),
        )
    }

    /// Prefers external `assets/localization/{en,ru}/main.ftl` files on disk for modding,
    /// falling back to the embedded tables for standalone executables.
    pub fn with_disk_or_defaults() -> Result<Self, DataError> {
        let en_disk = std::fs::read_to_string("assets/localization/en/main.ftl").ok();
        let ru_disk = std::fs::read_to_string("assets/localization/ru/main.ftl").ok();
        let en_src = en_disk
            .as_deref()
            .unwrap_or(include_str!("../../../assets/localization/en/main.ftl"));
        let ru_src = ru_disk
            .as_deref()
            .unwrap_or(include_str!("../../../assets/localization/ru/main.ftl"));
        match Self::from_ftl_sources(en_src, ru_src) {
            Ok(loc) => Ok(loc),
            Err(err) => {
                tracing::warn!(%err, "failed to parse disk localization files; using embedded defaults");
                Self::with_defaults()
            }
        }
    }

    pub fn locale(&self) -> Locale {
        self.active
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.active = locale;
    }

    pub fn toggle_locale(&mut self) {
        self.active = self.active.toggle();
    }

    /// Formats a localized message without arguments.
    pub fn t(&self, key: &str) -> String {
        self.t_args(key, None)
    }

    /// Formats a localized message with optional Fluent arguments.
    pub fn t_args(&self, key: &str, args: Option<&FluentArgs<'_>>) -> String {
        let bundle = match self.active {
            Locale::En => &self.en,
            Locale::Ru => &self.ru,
        };

        let Some(msg) = bundle.get_message(key) else {
            tracing::warn!(locale = self.active.code(), key, "missing localization key");
            return key.to_string();
        };
        let Some(pattern) = msg.value() else {
            tracing::warn!(
                locale = self.active.code(),
                key,
                "localization message has no value"
            );
            return key.to_string();
        };

        let mut errors = Vec::new();
        let value = bundle.format_pattern(pattern, args, &mut errors);
        if !errors.is_empty() {
            tracing::warn!(
                locale = self.active.code(),
                key,
                ?errors,
                "fluent formatting errors"
            );
        }
        value.into_owned()
    }
}

fn build_bundle(code: &str, source: &str) -> Result<FluentBundle<FluentResource>, DataError> {
    let langid: LanguageIdentifier = code
        .parse()
        .map_err(|e| DataError::InvalidLocale(code.to_string(), format!("{e}")))?;
    let resource = FluentResource::try_new(source.to_string())
        .map_err(|(_, errs)| DataError::FluentParse(format!("{code}: {errs:?}")))?;

    let mut bundle = FluentBundle::new_concurrent(vec![langid]);
    // Disable invisible Unicode bidi isolating chars so immediate-mode UIs render cleanly.
    bundle.set_use_isolating(false);
    bundle
        .add_resource(resource)
        .map_err(|errs| DataError::FluentParse(format!("{code}: {errs:?}")))?;
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_en_and_ru_strings() {
        let mut loc = Localizer::with_defaults().expect("default ftl files must parse");
        assert_eq!(loc.t("hud-paused"), "PAUSED");

        let mut args = FluentArgs::new();
        args.set("speed", 3);
        assert_eq!(loc.t_args("hud-speed", Some(&args)), "Speed 3");

        loc.set_locale(Locale::Ru);
        assert_eq!(loc.t("hud-paused"), "ПАУЗА");
        assert_eq!(loc.t_args("hud-speed", Some(&args)), "Скорость 3");
    }

    #[test]
    fn returns_key_when_missing() {
        let loc = Localizer::with_defaults().expect("default ftl files must parse");
        assert_eq!(loc.t("does-not-exist"), "does-not-exist");
    }

    #[test]
    fn en_and_ru_ftl_have_identical_keys() {
        let extract = |src: &str| -> std::collections::BTreeSet<String> {
            src.lines()
                .filter_map(|line| {
                    let trimmed = line.trim();
                    if trimmed.is_empty() || trimmed.starts_with('#') {
                        return None;
                    }
                    let (k, _) = trimmed.split_once('=')?;
                    let key = k.trim();
                    if !key.is_empty()
                        && key
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                    {
                        Some(key.to_string())
                    } else {
                        None
                    }
                })
                .collect()
        };
        let en = extract(include_str!("../../../assets/localization/en/main.ftl"));
        let ru = extract(include_str!("../../../assets/localization/ru/main.ftl"));
        assert_eq!(en, ru, "EN and RU localization key sets must match 1:1");
    }
}

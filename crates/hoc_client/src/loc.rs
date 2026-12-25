use bevy::prelude::*;
use hoc_data::loc::Localizer;

/// Bevy resource wrapping the Fluent localizer for Russian and English UI strings.
#[derive(Resource)]
pub struct LocResource(pub Localizer);

impl Default for LocResource {
    fn default() -> Self {
        let localizer = Localizer::with_disk_or_defaults()
            .expect("built-in assets/localization/{en,ru}/main.ftl files must parse");
        Self(localizer)
    }
}

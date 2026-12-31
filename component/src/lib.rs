//! Portals (`pulsar.portals`): the component crate of the plugin that owns
//! portals.
//!
//! - The component ([`component`]): `PortalComponent`, an opening that shows
//!   what is behind its partner (the other portal with its Link ID).
//! - Pairing ([`pairing`]): which portals are partners, and where they lead
//!   to, as the engine tells whoever asks (sound goes through them).
//! - Projection ([`projection`]): each frame the pairs are projected, and their chains (every opening with its
//!   view map, every route through them) published to the frame
//!   (`helio_portal_api::PORTAL_CHAIN_SET`). The engine runs it for every
//!   renderer as a space producer ([`PortalSync`]).
//! - The plugin's Helio feature ([`render_features`]: the chains pass, the
//!   aperture mask and the editor overlay,
//!   `helio_pass_portal_instances::PortalFeature`)
//!   and its settings from the project's portal settings
//!   ([`configure_renderer`], the group
//!   `helio_pass_portal_cull::settings::PORTALS`).
//!
//! - What the Problems panel says of them ([`findings`]): Link IDs that show
//!   nothing, and openings that lead back to themselves.
//!
//! What an editor shows through the portal overlay (labels, the geometry a
//! selected portal maps) are the overlay's payloads ([`PORTAL_DEBUG_TEXTS`],
//! [`PORTAL_DEBUG_GEOMETRY`]), which an editor publishes for its viewport.
//!
//! This crate registers nothing itself: the plugin's root crate
//! (`portals_plugin`) submits the component class, the passages, the space producer, the
//! features and the settings group, in one place.

pub mod component;
pub mod events;
#[cfg(feature = "gpu")]
pub mod findings;
pub mod pairing;
#[cfg(feature = "gpu")]
pub mod projection;
mod script;

pub use component::*;
#[cfg(feature = "gpu")]
pub use helio_pass_portal_instances::{PORTAL_DEBUG_GEOMETRY, PORTAL_DEBUG_TEXTS, PortalDebugText};
pub use pairing::{
    Pairing, Portal, PortalProblem, PortalWarning, authored_portals, pair_portals, passages,
    portals_of,
};
#[cfg(feature = "gpu")]
pub use projection::{PortalSync, build_resolver};

/// The editor viewport's debug mode for portal diagnostics: the renderer
/// keeps its colour output lit while the editor draws portal labels and
/// pairing overlays.
#[cfg(feature = "gpu")]
pub const PORTAL_DEBUG_VIEW_MODE: u32 = helio_portal_api::PORTAL_DEBUG_VIEW;

/// The portals' passes (the chains, the aperture mask) and the editor
/// overlay.
#[cfg(feature = "gpu")]
pub fn render_features() -> helio_feature_api::FeatureSet {
    helio_feature_api::FeatureSet::new().with(helio_pass_portal_instances::PortalFeature)
}

/// The features' settings from the project's portal settings.
#[cfg(feature = "gpu")]
pub fn configure_renderer(config: helio::RendererConfig) -> helio::RendererConfig {
    use engine_backend::subsystems::render::helio_renderer::project_settings;
    config.with_feature(helio_pass_portal_cull::PortalSettings::from_settings(
        &project_settings::resolved(&helio_pass_portal_cull::settings::PORTALS),
    ))
}

#[cfg(test)]
mod debug_view_tests {
    /// The editor's overlay is shown by the pass's own debug view. It was 35,
    /// which is another plugin's view (`Voxel Levels (Left Half)`).
    #[test]
    fn the_overlay_is_shown_by_the_portal_diagnostics_view() {
        assert_eq!(super::PORTAL_DEBUG_VIEW_MODE, 53);
    }
}

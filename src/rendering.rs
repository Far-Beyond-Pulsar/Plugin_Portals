//! What the portals plugin registers for a game that draws (and the editor). A
//! dedicated server is built without it.

use engine_backend::scene::SpaceProducerRegistration;
use engine_backend::subsystems::render::RenderFeatureRegistration;
use portals_component::PortalSync;
use pulsar_settings::project::rendering::SettingsGroupRegistration;

pub(crate) fn build(p: &mut pulsar_plugins::PluginBuilder) {
    // Each frame, every renderer pairs the authored portals and expands them
    // into views and recursion chains with slots in the frame's space table.
    p.add(SpaceProducerRegistration {
        origin: p.origin(),
        name: "portals",
        new: || Box::new(PortalSync::default()),
    });

    // The portals' passes (the chains every drawer draws through, the
    // aperture mask, the editor overlay), configured from the project's
    // portal settings.
    p.add(RenderFeatureRegistration {
        origin: p.origin(),
        features: portals_component::render_features,
        configure: portals_component::configure_renderer,
    });

    // The `project.portals` settings group.
    p.add(SettingsGroupRegistration {
        origin: p.origin(),
        group: &helio_pass_portal_cull::settings::PORTALS,
    });
}

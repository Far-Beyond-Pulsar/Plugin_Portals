//! What the portals plugin registers for a game (and the editor): every
//! runtime contribution, grouped by the engine seam it plugs into.

use engine_backend::scene::{ClassSpec, ComponentsBuilder};
use portals_component::{PORTAL_CLASS_NAME, PortalComponent, events};
use pulsar_world_registry::ComponentEventRegistration;

/// Everything the portals plugin registers for a game.
pub(crate) fn build(p: &mut pulsar_plugins::PluginBuilder) {
    // ── Component classes ───────────────────────────────────────────────────

    p.components()
        .class::<PortalComponent>(ClassSpec::default());

    // Where they lead to, for what spreads through open space.
    p.add(pulsar_solids::PassagesRegistration {
        origin: p.origin(),
        name: "portals",
        passages: portals_component::passages,
    });

    // What scripts hear when something goes through one.
    p.add(pulsar_solids::CrossingRegistration {
        origin: p.origin(),
        name: "portals",
        crossed: portals_component::events::crossed,
    });

    #[cfg(feature = "gpu")]
    crate::rendering::build(p);
}

/// Offers a portal's event to scripts.
macro_rules! component_event {
    ($event:ident) => {
        inventory::submit! {
            ComponentEventRegistration {
                class_name: PORTAL_CLASS_NAME,
                descriptor: || events::descriptor(events::$event),
                declaration: || events::declaration(events::$event),
            }
        }
    };
}

component_event!(ENTERED);
component_event!(EXITED);

#[cfg(test)]
mod tests {
    #[cfg(feature = "gpu")]
    #[test]
    fn registers_its_features_settings_and_space_producer() {
        let features =
            engine_backend::subsystems::render::helio_renderer::render_features::plugin_features();
        // The chains, the mask and the overlay (the cull crate holds no pass).
        assert!(
            features.ids().contains(&"helio.portals"),
            "features {:?}",
            features.ids()
        );
        assert!(
            pulsar_settings::project::rendering::groups()
                .iter()
                .any(|group| std::ptr::eq(*group, &helio_pass_portal_cull::settings::PORTALS))
        );
        assert!(
            pulsar_plugins::registered::<engine_backend::scene::SpaceProducerRegistration>()
                .any(|registration| registration.name == "portals")
        );
    }

    /// Every registration of the plugin names this root, so it resolves to
    /// the plugin's id.
    #[test]
    fn every_registration_resolves_to_the_plugin() {
        let ours: Vec<_> = pulsar_plugins::contributions()
            .into_iter()
            .filter(|summary| summary.origin == pulsar_plugins::origin!())
            .collect();
        assert!(
            ours.iter()
                .any(|summary| summary.category == "component.class")
        );
        for summary in &ours {
            assert_eq!(
                pulsar_plugins::plugin_of(summary.origin).map(|plugin| plugin.id.as_str()),
                Some("pulsar.portals"),
                "{summary:?}"
            );
        }
    }
}

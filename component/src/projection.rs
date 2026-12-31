//! Portals: pairing authored portals and feeding the portal passes.
//!
//! The only authored thing is [`PortalComponent`](crate::PortalComponent): an
//! opening, its size, and a **Link ID**. This module turns the authored
//! portals of a world into what the portal passes draw, each frame:
//!
//! 1. [`pair_portals`](crate::pairing::pair_portals) groups enabled, visible portals by Link ID. Exactly two
//!    with the same non-zero ID are partners; one alone or three or more are
//!    reported as problems and drawn as nothing.
//! 2. Each portal's pose is its object's world pose (rotation and translation;
//!    scale sizes the opening), relative to the frame's world origin like every
//!    other row the renderer reads.
//! 3. The feature's `SubLevelResolver` + `PortalProjectionBridge` turn the
//!    pairs into the frame's openings, each with the view map that places
//!    what it shows beyond it, and every route through them (a portal seen
//!    through portals) up to the settings' depth and count
//!    (`helio_pass_portal_cull::settings::PORTALS`).
//! 4. They go to the frame as `helio_portal_api::PORTAL_CHAIN_SET`: the
//!    portals' chains pass keeps the routes the camera sees and every drawer
//!    draws its content through them into the frame's own G-buffer. Nothing
//!    takes a slot in the frame's coordinate-space table: a route carries
//!    its composed map.
//!
//! [`PortalSync`] does it for one renderer: the engine makes one per renderer
//! (a registered space producer, `engine_backend::scene::SpaceProducer`).
//!
//! Portals inside a level instance need nothing extra: placed content is real
//! objects in the world, so a portal in a displayed level pairs with a portal
//! outside it exactly like any other.

use std::collections::HashSet;
use std::sync::Arc;

use engine_backend::scene::{SpaceProducer, SpaceTable};
use glam::{DMat4, DQuat, DVec3};
use helio_pass_portal_cull::components::PortalRow;
use helio_pass_portal_cull::{
    PortalProjectionBridge, PortalProjectionConfig, PortalSettings, SubLevelContents,
    SubLevelResolver, chain_set_with_spaces,
};
use helio_portal_api::{PORTAL_CHAIN_SET, PortalChainSet};
use pulsar_scene_model::frames::space_of;
use pulsar_scenedb::World;

use crate::pairing::{Pairing, PortalProblem, pair_portals, pose_of};

/// The resolver for `pairing`: one sublevel (the default level, in which all
/// portals of the world live), each portal naming its partner.
pub fn build_resolver(world: &World, pairing: &Pairing, origin: DVec3) -> SubLevelResolver {
    let mut rows = Vec::with_capacity(pairing.pairs.len() * 2);
    for (a, b) in &pairing.pairs {
        for (portal, partner) in [(a, b), (b, a)] {
            let Some((pose, half)) = pose_of(world, portal, origin) else {
                continue;
            };
            rows.push((
                portal.instance,
                PortalRow::new(Some(partner.instance), pose.as_mat4(), half),
            ));
        }
    }
    let mut resolver = SubLevelResolver::new();
    resolver.insert_sublevel(0, SubLevelContents::new([], rows));
    resolver
}

/// Builds the frame's chains each frame and publishes them.
pub struct PortalSync {
    /// Routes up to the settings' depth and count.
    bridge: PortalProjectionBridge,
    /// Problems already reported, so a standing problem is logged once.
    reported: HashSet<PortalProblem>,
    chains: Arc<PortalChainSet>,
    origin: DVec3,
    enabled: bool,
    watch: crate::findings::Watch,
}

impl Default for PortalSync {
    /// With the project's portal settings.
    fn default() -> Self {
        use engine_backend::subsystems::render::helio_renderer::project_settings;
        Self::with_settings(&PortalSettings::from_settings(&project_settings::resolved(
            &helio_pass_portal_cull::settings::PORTALS,
        )))
    }
}

impl PortalSync {
    /// Projecting routes as deep and as many as `settings` allow.
    pub fn with_settings(settings: &PortalSettings) -> Self {
        let config = PortalProjectionConfig {
            max_chain_depth: settings.max_chain_depth.max(1),
            max_chains: Some(settings.max_chains.max(1)),
            ..PortalProjectionConfig::default()
        };
        Self {
            bridge: PortalProjectionBridge::with_config(config).expect("a nonzero chain depth"),
            reported: HashSet::new(),
            chains: Arc::new(PortalChainSet::default()),
            origin: DVec3::ZERO,
            enabled: settings.enabled,
            watch: Default::default(),
        }
    }

    /// Rebuild the chains of `world` (relative to `origin`).
    pub fn rebuild(&mut self, world: &World, origin: DVec3) -> PortalChainSet {
        let pairing = pair_portals(world);
        let current: HashSet<PortalProblem> = pairing.problems.iter().copied().collect();
        for problem in &current {
            if self.reported.insert(*problem) {
                tracing::warn!("{problem}");
            }
        }
        self.reported.retain(|problem| current.contains(problem));
        if pairing.pairs.is_empty() {
            return PortalChainSet::default();
        }
        let resolver = build_resolver(world, &pairing, origin);
        // The poses in f64 about the origin: the openings' maps compose from
        // these, not the resolver's f32 rows.
        let endpoints: std::collections::HashMap<_, _> = pairing
            .pairs
            .iter()
            .flat_map(|(a, b)| [a, b])
            .filter_map(|portal| {
                Some((
                    portal.instance,
                    (
                        pose_of(world, portal, origin)?.0,
                        space_of(world, portal.owner),
                    ),
                ))
            })
            .collect();
        match self.bridge.build(&resolver) {
            Ok(frame) => chain_set_with_spaces(
                &frame,
                |entity| endpoints.get(&entity).map(|(pose, _)| *pose),
                |entity| endpoints.get(&entity).map_or(0, |(_, space)| *space),
            ),
            Err(error) => {
                tracing::warn!("portals not drawn: {error}");
                PortalChainSet::default()
            }
        }
    }

    /// The chains last published.
    pub fn chains(&self) -> &Arc<PortalChainSet> {
        &self.chains
    }
}

impl SpaceProducer for PortalSync {
    fn camera_traversal_enabled(&self) -> bool {
        self.enabled
    }

    fn traverse_camera(&self, start: DVec3, end: DVec3, space: u32) -> Option<(DVec3, DQuat, u32)> {
        if !self.enabled {
            return None;
        }
        let (position, rotation, space) =
            self.chains
                .traverse(start - self.origin, end - self.origin, space)?;
        Some((position + self.origin, rotation, space))
    }

    fn apply(
        &mut self,
        world: &World,
        origin: DVec3,
        _table: &mut SpaceTable,
        payloads: &mut helio_core::ScenePayloads,
    ) {
        let chains = self.rebuild(world, origin);
        self.origin = origin;
        if *self.chains != chains {
            self.chains = Arc::new(chains);
        }
        payloads.insert(&PORTAL_CHAIN_SET, self.chains.clone());
        if self.enabled {
            self.watch.look(world, std::time::Instant::now());
        }
    }

    fn derivation(
        &self,
        _device: &wgpu::Device,
    ) -> Option<Box<dyn helio_scene_join::SceneDerivation>> {
        None
    }
}

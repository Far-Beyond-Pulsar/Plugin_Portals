//! Pairing authored portals and the projection a renderer runs for them
//! (`portals_component::projection`): two portals with one Link ID are
//! partners, one alone or three are reported, a hidden or disabled portal
//! leaves its partner alone, and the projection takes its spaces from the
//! shared table. Moved from the component crate's unit tests: attaching a
//! portal needs its class registered, which the root does.

// The plugin as a game links it: its root, with every registration.
use portals_plugin as _;

use std::sync::Arc;

use engine_backend::scene::{SpaceProducer, SpaceTable};
use glam::{DVec3, Mat4};
use helio_pass_portal_cull::portal_view_map;
use helio_portal_api::PORTAL_CHAIN_SET;
use portals_component::{
    PortalComponent as AuthoredPortal, PortalProblem, PortalSync, PortalWarning, pair_portals,
    portals_of,
};
use pulsar_scene_model::components::Transform;
use pulsar_scene_model::hierarchy_transform::world_matrix_of;
use pulsar_scene_model::world_ext::{SceneWorldExt, SpawnObject};
use pulsar_scene_model::{TransformValue, Visibility};
use pulsar_scenedb::{Entity, World};

fn portal_at(world: &mut World, link_id: i32, position: [f64; 3]) -> Entity {
    let object = world
        .spawn_object(SpawnObject::new("portal").with_transform(TransformValue {
            position,
            ..TransformValue::default()
        }))
        .unwrap();
    pulsar_world_registry::attach_value(
        world,
        object,
        AuthoredPortal {
            link_id,
            ..AuthoredPortal::default()
        },
    )
    .unwrap();
    object
}

#[test]
fn two_portals_with_one_link_id_are_partners() {
    let mut world = World::new();
    portal_at(&mut world, 5, [0.0; 3]);
    portal_at(&mut world, 5, [20.0, 0.0, 0.0]);
    portal_at(&mut world, 0, [1.0, 0.0, 0.0]);
    let pairing = pair_portals(&world);
    assert_eq!(
        pairing.pairs.len(),
        1,
        "an unlinked portal pairs with nothing"
    );
    assert!(pairing.problems.is_empty());
}

/// What sound goes through is what is drawn: a place before one portal is
/// where the picture in the other shows it.
#[test]
fn a_pair_leads_both_ways_as_it_is_seen() {
    let mut world = World::new();
    let turned = |world: &mut World, position, degrees| {
        let portal = portal_at(world, 5, position);
        let mut transform = world.get_mut::<Transform>(portal).unwrap();
        transform.get_mut().rotation = [0.0, degrees, 0.0];
        portal
    };
    let a = turned(&mut world, [1.0, 1.5, 2.0], 30.0);
    let b = turned(&mut world, [20.0, 3.0, -4.0], -100.0);
    let passages = pulsar_solids::passages(&world);
    assert_eq!(passages.len(), 2);
    let pose = |portal| world_matrix_of(&world, portal).unwrap();
    let place = DVec3::new(18.0, 2.0, -7.0);
    for (passage, entry, exit) in [(passages[0], a, b), (passages[1], b, a)] {
        assert_eq!(passage.entry.half.to_array(), [1.0, 1.5]);
        let map = portal_view_map(pose(entry).as_mat4(), pose(exit).as_mat4());
        let drawn = map.transform_point3(place.as_vec3()).as_dvec3();
        let at = passage.exit.turn.inverse() * (place - passage.exit.centre);
        let behind = DVec3::new(-at.x, at.y, -at.z);
        let heard = passage.entry.centre + passage.entry.turn * behind;
        assert!(heard.abs_diff_eq(drawn, 1e-4), "{heard} and {drawn}");
        // It comes out towards whoever looks: from local -Z.
        let out = passage.entry.turn * DVec3::Z;
        assert!(out.dot(pose(entry).z_axis.truncate()) < -0.99);
    }
}

#[test]
fn one_or_three_portals_with_an_id_are_reported() {
    let mut world = World::new();
    portal_at(&mut world, 1, [0.0; 3]);
    for _ in 0..3 {
        portal_at(&mut world, 2, [0.0; 3]);
    }
    let pairing = pair_portals(&world);
    assert!(pairing.pairs.is_empty());
    assert_eq!(
        pairing.problems,
        [
            PortalProblem::Alone { link_id: 1 },
            PortalProblem::Crowded {
                link_id: 2,
                count: 3
            }
        ]
    );
}

#[test]
fn a_pair_with_a_bad_destination_is_warned_about_and_still_pairs() {
    let mut world = World::new();
    portal_at(&mut world, 4, [0.0; 3]);
    let far = portal_at(&mut world, 4, [20.0, 0.0, 0.0]);
    assert!(pair_portals(&world).warnings.is_empty());
    let scale = |world: &mut World, scale| {
        world.get_mut::<Transform>(far).unwrap().get_mut().scale = scale;
    };
    scale(&mut world, [2.0, 1.0, 1.0]);
    let pairing = pair_portals(&world);
    assert_eq!(
        pairing.warnings,
        [PortalWarning::SizeMismatch { link_id: 4 }]
    );
    assert_eq!(pairing.pairs.len(), 1);
    scale(&mut world, [0.0, 1.0, 1.0]);
    assert_eq!(
        pair_portals(&world).warnings,
        [PortalWarning::BadTransform { link_id: 4 }]
    );
}

#[test]
fn a_hidden_or_disabled_portal_leaves_its_partner_alone() {
    let mut world = World::new();
    let a = portal_at(&mut world, 7, [0.0; 3]);
    portal_at(&mut world, 7, [5.0, 0.0, 0.0]);
    assert_eq!(pair_portals(&world).pairs.len(), 1);
    world.get_mut::<Visibility>(a).unwrap().visible = false;
    let pairing = pair_portals(&world);
    assert!(pairing.pairs.is_empty());
    assert_eq!(pairing.problems, [PortalProblem::Alone { link_id: 7 }]);
}

#[test]
fn a_pair_publishes_its_chains_and_takes_no_table_slot() {
    let mut world = World::new();
    portal_at(&mut world, 3, [0.0, 0.0, 0.0]);
    portal_at(&mut world, 3, [50.0, 0.0, 0.0]);
    let mut sync = PortalSync::default();
    let mut table = SpaceTable::new(vec![Mat4::IDENTITY, Mat4::IDENTITY]);
    let mut payloads = helio_core::ScenePayloads::default();
    sync.apply(&world, DVec3::ZERO, &mut table, &mut payloads);
    let chains = payloads
        .get(&PORTAL_CHAIN_SET)
        .expect("the chains are published");
    // One direct route per direction, then the deeper ones (a portal seen
    // through its partner), shallowest first.
    let direct: Vec<_> = chains
        .chains
        .iter()
        .filter(|route| route.openings.len() == 1)
        .collect();
    assert_eq!(direct.len(), 2, "one direct route per direction");
    assert!(
        chains.chains.len() > 2,
        "routes through both portals in turn"
    );
    assert!(
        chains
            .chains
            .windows(2)
            .all(|pair| pair[0].openings.len() <= pair[1].openings.len())
    );
    // Each direct opening's map places what it shows beyond it: the
    // partner's position lands at its own.
    for route in &direct {
        let opening = &chains.openings[route.openings[0] as usize];
        let here = opening.transform.w_axis.truncate();
        let partner = direct
            .iter()
            .map(|other| &chains.openings[other.openings[0] as usize])
            .find(|other| other.transform.w_axis.truncate().distance(here) > 1.0)
            .unwrap()
            .transform
            .w_axis
            .truncate();
        assert!(
            opening
                .content_to_drawn
                .transform_point3(partner)
                .distance(here)
                < 1e-3
        );
    }
    // What a portal shows carries its own map: the frame's table keeps only
    // its own slots.
    assert_eq!(table.matrices().len(), 2);
    let mut again = helio_core::ScenePayloads::default();
    sync.apply(
        &world,
        DVec3::ZERO,
        &mut SpaceTable::new(vec![Mat4::IDENTITY, Mat4::IDENTITY]),
        &mut again,
    );
    assert!(
        Arc::ptr_eq(&chains, &again.get(&PORTAL_CHAIN_SET).unwrap()),
        "unchanged chains are the same payload"
    );
}

/// A crossing is told to the portal it went in at and the one it came out of.
#[test]
fn a_passage_names_the_portals_at_its_ends() {
    let mut world = World::new();
    let a = portal_at(&mut world, 5, [0.0; 3]);
    let b = portal_at(&mut world, 5, [20.0, 0.0, 0.0]);
    for passage in pulsar_solids::passages(&world) {
        let (entry, exit) = portals_of(&world, &passage).unwrap();
        let (from, to) = if passage.entry.centre.x < 10.0 {
            (a, b)
        } else {
            (b, a)
        };
        assert_eq!((entry.owner, exit.owner), (from, to));
    }
}

/// What the Problems panel says: which objects a Link ID without a pair is on,
/// and which openings show themselves again.
#[test]
fn findings_name_portals_that_show_nothing_or_repeat() {
    use portals_component::findings::findings;
    let keys = |world: &World| -> Vec<String> {
        let mut keys: Vec<_> = findings(world).into_iter().map(|found| found.key).collect();
        keys.sort();
        keys
    };
    let turned = |world: &mut World, object: Entity, degrees: f32| {
        world
            .get_mut::<Transform>(object)
            .unwrap()
            .get_mut()
            .rotation = [0.0, degrees, 0.0];
    };

    let mut world = World::new();
    portal_at(&mut world, 1, [0.0; 3]);
    for x in 0..3 {
        portal_at(&mut world, 2, [f64::from(x) * 10.0, 0.0, 50.0]);
    }
    assert_eq!(keys(&world), ["alone:1", "crowded:2"]);
    let alone = &findings(&world)[0];
    assert!(alone.detail.contains("portal leads nowhere"), "{alone:?}");

    // A corridor whose two ends are partners and face each other repeats.
    let mut world = World::new();
    portal_at(&mut world, 5, [0.0; 3]);
    let end = portal_at(&mut world, 5, [0.0, 0.0, -20.0]);
    turned(&mut world, end, 180.0);
    assert_eq!(keys(&world), ["loop:5"]);
    // Both looking the same way, neither shows the other's front.
    turned(&mut world, end, 0.0);
    assert!(keys(&world).is_empty());

    // Two pairs that lead to each other are one loop.
    let mut world = World::new();
    portal_at(&mut world, 1, [0.0; 3]);
    let a = portal_at(&mut world, 1, [1000.0, 0.0, 0.0]);
    let b = portal_at(&mut world, 2, [1000.0, 0.0, -20.0]);
    turned(&mut world, b, 180.0);
    let c = portal_at(&mut world, 2, [0.0, 0.0, -20.0]);
    turned(&mut world, c, 180.0);
    assert_eq!(keys(&world), ["loop:1+2"]);
    turned(&mut world, a, 180.0);
    assert!(keys(&world).is_empty(), "{:?}", keys(&world));
}

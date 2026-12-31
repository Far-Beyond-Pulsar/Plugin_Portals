//! Which portals of a world are partners, where they are, and what the rest of
//! the engine is told of them ([`passages`]). It draws nothing.

use std::collections::BTreeMap;

use glam::{DMat4, DQuat, DVec2, DVec3};
use pulsar_scene_model::attachments::enabled_components;
use pulsar_scene_model::hierarchy_transform::world_matrix_of;
use pulsar_scene_model::shown::is_shown;
use pulsar_scenedb::{Entity, World};
use pulsar_solids::{Opening, Passage};

use crate::PortalComponent as AuthoredPortal;

/// One enabled, visible authored portal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portal {
    /// The component instance (unique even if an object holds several).
    pub instance: Entity,
    pub owner: Entity,
    pub link_id: i32,
    pub width: f32,
    pub height: f32,
}

/// Why a Link ID shows nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortalProblem {
    /// One enabled portal has this ID and no partner.
    Alone { link_id: i32 },
    /// More than two portals share this ID.
    Crowded { link_id: i32, count: usize },
}

impl std::fmt::Display for PortalProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Alone { link_id } => {
                write!(
                    f,
                    "portal Link ID {link_id} has no partner (needs exactly two)"
                )
            }
            Self::Crowded { link_id, count } => write!(
                f,
                "portal Link ID {link_id} is shared by {count} portals (needs exactly two)"
            ),
        }
    }
}

/// Why a pair that draws may not behave as it looks. The pair still works.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortalWarning {
    /// The two openings differ in size, so what fills one does not fill the
    /// other: a body can leave beyond the edge of the smaller frame.
    SizeMismatch { link_id: i32 },
    /// An opening has no size, or a position, scale or size that is not a
    /// number.
    BadTransform { link_id: i32 },
}

impl std::fmt::Display for PortalWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SizeMismatch { link_id } => write!(
                f,
                "the two portals with Link ID {link_id} have openings of different sizes"
            ),
            Self::BadTransform { link_id } => write!(
                f,
                "a portal with Link ID {link_id} has an opening with no size or an invalid transform"
            ),
        }
    }
}

/// How far two openings' half extents may differ, as a share of the larger.
const SIZE_TOLERANCE: f64 = 0.01;

/// The partners found in a world, the Link IDs that did not pair and what is
/// wrong with those that did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pairing {
    pub pairs: Vec<(Portal, Portal)>,
    pub problems: Vec<PortalProblem>,
    pub warnings: Vec<PortalWarning>,
}

/// Every enabled authored portal of a shown object.
pub fn authored_portals(world: &World) -> Vec<Portal> {
    let mut portals: Vec<Portal> = enabled_components::<AuthoredPortal>(world)
        .filter(|(_, owner, portal)| {
            portal.enabled && portal.link_id != 0 && is_shown(world, *owner)
        })
        .map(|(instance, owner, portal)| Portal {
            instance,
            owner,
            link_id: portal.link_id,
            width: portal.width,
            height: portal.height,
        })
        .collect();
    portals.sort_by_key(|portal| portal.instance.bits());
    portals
}

/// Group portals by Link ID: exactly two make a pair.
pub fn pair_portals(world: &World) -> Pairing {
    let mut by_id: BTreeMap<i32, Vec<Portal>> = BTreeMap::new();
    for portal in authored_portals(world) {
        by_id.entry(portal.link_id).or_default().push(portal);
    }
    let mut pairing = Pairing::default();
    for (link_id, group) in by_id {
        match group.as_slice() {
            [a, b] => {
                pairing.pairs.push((*a, *b));
                pairing.warnings.extend(check_pair(world, link_id, a, b));
            }
            [_] => pairing.problems.push(PortalProblem::Alone { link_id }),
            many => pairing.problems.push(PortalProblem::Crowded {
                link_id,
                count: many.len(),
            }),
        }
    }
    pairing
}

/// An opening's half extent in the world, `None` if the portal's transform or
/// size is not usable.
fn half_extent(world: &World, portal: &Portal) -> Option<DVec2> {
    let matrix = world_matrix_of(world, portal.owner)?;
    let (scale, _, translation) = matrix.to_scale_rotation_translation();
    let half = DVec2::new(
        f64::from(portal.width) * scale.x.abs() * 0.5,
        f64::from(portal.height) * scale.y.abs() * 0.5,
    );
    (translation.is_finite() && half.is_finite() && half.min_element() > 0.0).then_some(half)
}

fn check_pair(world: &World, link_id: i32, a: &Portal, b: &Portal) -> Option<PortalWarning> {
    let (Some(a), Some(b)) = (half_extent(world, a), half_extent(world, b)) else {
        return Some(PortalWarning::BadTransform { link_id });
    };
    let largest = a.max(b);
    let differs = ((a - b).abs() / largest).max_element() > SIZE_TOLERANCE;
    differs.then_some(PortalWarning::SizeMismatch { link_id })
}

/// A portal's pose and opening: the object's world rotation and translation
/// (relative to `origin`), and half the opening's extent scaled by the object's
/// world scale along its own X and Y.
pub(crate) fn pose_of(world: &World, portal: &Portal, origin: DVec3) -> Option<(DMat4, [f32; 2])> {
    let matrix = world_matrix_of(world, portal.owner)?;
    let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
    if !(scale.x.is_finite() && scale.y.is_finite()) {
        return None;
    }
    let pose = DMat4::from_rotation_translation(
        if rotation.is_finite() {
            rotation
        } else {
            DQuat::IDENTITY
        },
        translation - origin,
    );
    let half = [
        (f64::from(portal.width) * scale.x.abs() * 0.5) as f32,
        (f64::from(portal.height) * scale.y.abs() * 0.5) as f32,
    ];
    Some((pose, half))
}

/// A portal as one side of a passage.
pub(crate) fn opening(world: &World, portal: &Portal) -> Option<Opening> {
    let (pose, half) = pose_of(world, portal, DVec3::ZERO)?;
    // It is looked at from its local -Z.
    let turn = DQuat::from_mat4(&pose) * DQuat::from_rotation_y(std::f64::consts::PI);
    Some(Opening {
        centre: pose.w_axis.truncate(),
        turn,
        half: DVec2::new(f64::from(half[0]), f64::from(half[1])),
    })
}

/// The portals `passage` goes in at and comes out of: the pair whose openings
/// are nearest its ends, as they are now.
pub fn portals_of(world: &World, passage: &Passage) -> Option<(Portal, Portal)> {
    pair_portals(world)
        .pairs
        .into_iter()
        .flat_map(|(a, b)| [(a, b), (b, a)])
        .filter_map(|(a, b)| {
            let (entry, exit) = (opening(world, &a)?, opening(world, &b)?);
            let away = entry.centre.distance(passage.entry.centre)
                + exit.centre.distance(passage.exit.centre);
            Some((away, (a, b)))
        })
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, pair)| pair)
}

/// Every pair as two passages, one each way
/// (`pulsar_solids::PassagesRegistration`): sound goes through them.
pub fn passages(world: &World, out: &mut Vec<Passage>) {
    for (a, b) in pair_portals(world).pairs {
        if let (Some(a), Some(b)) = (opening(world, &a), opening(world, &b)) {
            out.push(Passage { entry: a, exit: b });
            out.push(Passage { entry: b, exit: a });
        }
    }
}

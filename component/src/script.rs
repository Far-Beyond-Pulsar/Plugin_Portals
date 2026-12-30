//! A portal as scripts see it, beside its properties: linking two, and where
//! what goes into one comes out.

use glam::{DVec3, Vec3};
use pulsar_scene_model::attachments::{enabled_components_of, owner_of};
use pulsar_scenedb::{Entity, World, component_methods};
use pulsar_solids::Passage;

use crate::PortalComponent;
use crate::pairing::{opening, pair_portals};

/// The partner of the portal `instance`, as `(the passage into this one and
/// out of the partner, the partner's object)`.
fn partner(world: &World, instance: Entity) -> Option<(Passage, Entity)> {
    pair_portals(world).pairs.into_iter().find_map(|(a, b)| {
        let (this, other) = match instance {
            i if i == a.instance => (a, b),
            i if i == b.instance => (b, a),
            _ => return None,
        };
        let passage = Passage {
            entry: opening(world, &this)?,
            exit: opening(world, &other)?,
        };
        Some((passage, other.owner))
    })
}

/// The passage through the portal `instance`, or why there is none.
fn passage(world: &World, instance: Entity) -> Result<Passage, String> {
    partner(world, instance)
        .map(|(passage, _)| passage)
        .ok_or_else(|| "the portal has no partner".into())
}

/// `direction`, going into `passage`, as it comes out of it: turned round, as
/// one leaves the far opening by its front.
fn turned(passage: &Passage, direction: DVec3) -> DVec3 {
    let local = passage.entry.turn.inverse() * direction;
    passage.exit.turn * DVec3::new(-local.x, local.y, -local.z)
}

/// Where `point` before the entry is, seen from the exit.
fn carried(passage: &Passage, point: DVec3) -> DVec3 {
    passage.exit.centre + turned(passage, point - passage.entry.centre)
}

/// Sets the Link ID of every portal that has one of `ids` to zero.
fn free(world: &mut World, ids: &[i32]) {
    let held: Vec<Entity> = world
        .query::<&PortalComponent>()
        .filter(|(_, portal)| portal.link_id != 0 && ids.contains(&portal.link_id))
        .map(|(instance, _)| instance)
        .collect();
    for instance in held {
        if let Some(mut portal) = world.get_mut::<PortalComponent>(instance) {
            portal.link_id = 0;
        }
    }
}

#[component_methods]
impl PortalComponent {
    /// Makes this portal and the one on `other` partners, under a Link ID no
    /// other portal has. Whatever either was linked to before is left unlinked.
    #[world_method(category = "Portal")]
    fn link_to(world: &mut World, entity: Entity, other: Entity) -> Result<(), String> {
        if owner_of(world, entity) == Some(other) {
            return Err("a portal cannot be linked to its own object".into());
        }
        let (there, there_id) = enabled_components_of::<PortalComponent>(world, other)
            .first()
            .map(|(instance, portal)| (*instance, portal.link_id))
            .ok_or("that object has no portal")?;
        let here_id = world
            .get::<PortalComponent>(entity)
            .ok_or("PortalComponent is missing")?
            .link_id;
        free(world, &[here_id, there_id]);
        let used = world
            .query::<&PortalComponent>()
            .map(|(_, portal)| portal.link_id)
            .max()
            .unwrap_or(0);
        for instance in [entity, there] {
            if let Some(mut portal) = world.get_mut::<PortalComponent>(instance) {
                portal.link_id = used.max(0).saturating_add(1);
            }
        }
        Ok(())
    }

    /// Unlinks this portal and its partner.
    #[world_method(category = "Portal")]
    fn unlink(world: &mut World, entity: Entity) -> Result<(), String> {
        let id = world
            .get::<PortalComponent>(entity)
            .ok_or("PortalComponent is missing")?
            .link_id;
        free(world, &[id]);
        Ok(())
    }

    /// Whether it has exactly one partner that shows.
    #[world_method(pure, category = "Portal")]
    fn is_linked(world: &World, entity: Entity) -> Result<bool, String> {
        Ok(partner(world, entity).is_some())
    }

    /// The object of its partner.
    #[world_method(pure, category = "Portal")]
    fn linked_object(world: &World, entity: Entity) -> Result<Entity, String> {
        partner(world, entity)
            .map(|(_, object)| object)
            .ok_or_else(|| "the portal has no partner".into())
    }

    /// Where something at `point` is once it has gone through: for moving it to
    /// the partner.
    #[world_method(pure, category = "Portal")]
    fn point_through(world: &World, entity: Entity, point: Vec3) -> Result<Vec3, String> {
        Ok(carried(&passage(world, entity)?, point.as_dvec3()).as_vec3())
    }

    /// Which way `direction` points once it has gone through: for a velocity or
    /// a facing.
    #[world_method(pure, category = "Portal")]
    fn direction_through(world: &World, entity: Entity, direction: Vec3) -> Result<Vec3, String> {
        Ok(turned(&passage(world, entity)?, direction.as_dvec3()).as_vec3())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DQuat, DVec2};
    use pulsar_solids::Opening;

    fn opening_at(centre: DVec3, turn: DQuat) -> Opening {
        Opening {
            centre,
            turn,
            half: DVec2::ONE,
        }
    }

    #[test]
    fn what_goes_in_at_the_front_comes_out_of_the_front() {
        let passage = Passage {
            entry: opening_at(DVec3::ZERO, DQuat::IDENTITY),
            exit: opening_at(DVec3::X * 10.0, DQuat::IDENTITY),
        };
        // Walking in, against the entry's +Z, one walks out along the exit's.
        assert!(turned(&passage, -DVec3::Z).abs_diff_eq(DVec3::Z, 1e-9));
        // A step past the entry is a step out of the exit, left for right.
        let out = carried(&passage, DVec3::new(0.5, 0.25, -1.0));
        assert!(out.abs_diff_eq(DVec3::new(9.5, 0.25, 1.0), 1e-9), "{out}");
    }
}

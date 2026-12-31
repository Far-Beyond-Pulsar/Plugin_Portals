//! What the Problems panel says of a world's portals: a Link ID that shows
//! nothing, and openings that lead back to themselves, whose view repeats
//! until the recursion depth cuts it off.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use glam::DVec3;
use helio_pass_portal_cull::settings::{MAX_CHAIN_DEPTH, PORTALS};
use pulsar_findings::{Action, Category, Finding, Location, SettingsWindow, Severity};
use pulsar_scene_model::components::Name;
use pulsar_scenedb::{Entity, World};
use pulsar_solids::Opening;

use crate::pairing::{Pairing, Portal, PortalProblem, authored_portals, opening, pair_portals};

/// How often the portals are looked at. What is listed held for two looks, so
/// a portal passing by lists nothing.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Corners this near another opening's plane are in it, not before it.
const IN_PLANE: f64 = 1.0e-3;
/// The most objects a finding names.
const NAMED: usize = 4;

/// The Link IDs of openings that lead back to themselves: from where one comes
/// out, it can be looked into again, at once or through others. Each set is
/// one loop. What stands between the openings is not asked about.
pub fn loops(world: &World, pairing: &Pairing) -> BTreeSet<BTreeSet<i32>> {
    let openings: Vec<(i32, Opening, Opening)> = pairing
        .pairs
        .iter()
        .flat_map(|(a, b)| [(a, b), (b, a)])
        .filter_map(|(entry, exit)| {
            Some((entry.link_id, opening(world, entry)?, opening(world, exit)?))
        })
        .collect();
    // What can be looked into from where each comes out.
    let next: Vec<Vec<usize>> = openings
        .iter()
        .map(|(_, _, exit)| {
            (0..openings.len())
                .filter(|&other| sees(exit, &openings[other].1))
                .collect()
        })
        .collect();
    let reached: Vec<BTreeSet<usize>> = (0..openings.len())
        .map(|start| {
            let mut reached = BTreeSet::new();
            let mut left = next[start].clone();
            while let Some(at) = left.pop() {
                if reached.insert(at) {
                    left.extend(&next[at]);
                }
            }
            reached
        })
        .collect();
    (0..openings.len())
        .filter(|&start| reached[start].contains(&start))
        .map(|start| {
            reached[start]
                .iter()
                .filter(|&&at| reached[at].contains(&start))
                .map(|&at| openings[at].0)
                .collect()
        })
        .collect()
}

/// Whether the front of `other` can be seen from the front of `from`.
fn sees(from: &Opening, other: &Opening) -> bool {
    in_front(from, other) && in_front(other, from)
}

/// Whether any corner of `other` is before the plane of `opening`.
fn in_front(opening: &Opening, other: &Opening) -> bool {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .into_iter()
        .any(|(x, y)| {
            let corner = DVec3::new(x * other.half.x, y * other.half.y, 0.0);
            let away = other.centre + other.turn * corner - opening.centre;
            away.dot(opening.turn * DVec3::Z) > IN_PLANE
        })
}

/// The names of the objects of `portals`.
fn names<'a>(world: &World, portals: impl IntoIterator<Item = &'a Portal>) -> String {
    let owners: HashSet<Entity> = portals.into_iter().map(|portal| portal.owner).collect();
    let mut names: Vec<String> = owners
        .into_iter()
        .map(|owner| {
            let name = world.get::<Name>(owner).map(|name| name.0.clone());
            name.unwrap_or_else(|| "an unnamed object".into())
        })
        .collect();
    names.sort();
    let more = names.len().saturating_sub(NAMED);
    names.truncate(NAMED);
    let listed = names.join(", ");
    match more {
        0 => listed,
        more => format!("{listed} and {more} more"),
    }
}

/// Everything there is to say of `world`'s portals.
pub fn findings(world: &World) -> Vec<Finding> {
    let pairing = pair_portals(world);
    let mut by_id: BTreeMap<i32, Vec<Portal>> = BTreeMap::new();
    for portal in authored_portals(world) {
        by_id.entry(portal.link_id).or_default().push(portal);
    }
    let unpaired = pairing.problems.iter().map(|problem| match *problem {
        PortalProblem::Alone { link_id } => Finding::new(
            format!("alone:{link_id}"),
            Category::Project,
            Severity::Warning,
            format!("Portal Link ID {link_id} has only one portal, which shows nothing"),
        )
        .detail(format!(
            "{} leads nowhere. Give a second portal Link ID {link_id}. If there is one, check \
             that it is enabled and visible.",
            names(world, &by_id[&link_id]),
        )),
        PortalProblem::Crowded { link_id, count } => Finding::new(
            format!("crowded:{link_id}"),
            Category::Project,
            Severity::Warning,
            format!("Portal Link ID {link_id} is on {count} portals, which show nothing"),
        )
        .detail(format!(
            "Two portals make a pair, and with more it is not known which belong together: {}. \
             Give each pair a Link ID of its own.",
            names(world, &by_id[&link_id]),
        )),
    });
    let endless = loops(world, &pairing).into_iter().map(|links| {
        let portals = links.iter().flat_map(|link| &by_id[link]);
        let ids: Vec<String> = links.iter().map(i32::to_string).collect();
        let depth = PORTALS
            .setting(MAX_CHAIN_DEPTH)
            .map_or(MAX_CHAIN_DEPTH, |setting| setting.label);
        Finding::new(
            format!("loop:{}", ids.join("+")),
            Category::Performance,
            Severity::Info,
            format!("The view through portal Link ID {} repeats", ids.join(", ")),
        )
        .detail(format!(
            "{} can be seen again from where they lead to, so each shows itself inside itself, \
             and the content is drawn again for every repeat. {depth} says how many are drawn. \
             Lower it if this is slow, or turn one of the openings away if it is not meant.",
            names(world, portals),
        ))
        .location(Location::Setting {
            window: SettingsWindow::Project,
            namespace: pulsar_settings::project::NS.into(),
            owner: PORTALS.key.into(),
            key: MAX_CHAIN_DEPTH.into(),
        })
        .action(
            "Open Portals settings",
            Action::OpenSettings {
                window: SettingsWindow::Project,
                page: Some(PORTALS.title.into()),
            },
        )
    });
    unpaired
        .chain(endless)
        .map(|finding| finding.subject("Portals"))
        .collect()
}

/// One renderer's findings, withdrawn when it goes.
pub(crate) struct Watch {
    source: String,
    looked: Option<Instant>,
    /// What the last look found.
    seen: Vec<Finding>,
}

impl Default for Watch {
    fn default() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        Self {
            source: format!("Portals#{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            looked: None,
            seen: Vec::new(),
        }
    }
}

impl Watch {
    /// Look at `world`'s portals when it is time to, and say what was there the
    /// time before too.
    pub(crate) fn look(&mut self, world: &World, now: Instant) {
        if self.looked.is_some_and(|last| now < last + LOOK_EVERY) {
            return;
        }
        self.looked = Some(now);
        let found = findings(world);
        if found == self.seen {
            pulsar_findings::publish(&self.source, found);
        } else {
            self.seen = found;
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        pulsar_findings::publish(&self.source, Vec::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DQuat, DVec2};

    fn facing(centre: [f64; 3], degrees: f64) -> Opening {
        Opening {
            centre: centre.into(),
            turn: DQuat::from_rotation_y(degrees.to_radians()),
            half: DVec2::ONE,
        }
    }

    #[test]
    fn openings_see_each_other_only_front_to_front() {
        let here = facing([0.0; 3], 0.0);
        assert!(sees(&here, &facing([0.0, 0.0, 10.0], 180.0)));
        // Behind it, turned away, and side by side in one wall.
        assert!(!sees(&here, &facing([0.0, 0.0, -10.0], 0.0)));
        assert!(!sees(&here, &facing([0.0, 0.0, 10.0], 0.0)));
        assert!(!sees(&here, &facing([5.0, 0.0, 0.0], 0.0)));
        // Around a corner.
        assert!(sees(&here, &facing([5.0, 0.0, 5.0], -90.0)));
    }
}

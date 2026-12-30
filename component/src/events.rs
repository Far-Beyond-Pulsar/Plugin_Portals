//! What a portal tells scripts: that something went in at it, or came out.
//!
//! The events are in the `portals` namespace, on the portal's object, its
//! component and what went through. Each carries the portal's object
//! (`entity`), the component (`component`) and what went through (`other`).

use pulsar_events::gamma::{Channel, DynEvent, DynValue, EventDescriptor, FieldType};
use pulsar_events::{EventCategory, EventHub};
use pulsar_scenedb::{Entity, World};
use pulsar_solids::Crossing;
use pulsar_world_registry::pulsar_script_vm::{EventDecl, EventField, Type};

use crate::PORTAL_CLASS_NAME;
use crate::pairing::{Portal, portals_of};

const NAMESPACE: &str = "portals";
const FIELDS: [&str; 3] = ["entity", "component", "other"];

/// Something went in at this portal.
pub const ENTERED: &str = "entered";
/// Something came out of this portal.
pub const EXITED: &str = "exited";

fn local_name(event: &str) -> String {
    format!("{PORTAL_CLASS_NAME}.{event}")
}

/// The Gamma descriptor of `event`.
pub fn descriptor(event: &str) -> EventDescriptor {
    EventDescriptor::dynamic_in(
        NAMESPACE,
        local_name(event),
        FIELDS.map(|field| (field, FieldType::U64)),
    )
    .expect("`portals` is not a reserved namespace")
}

/// The script-side declaration of `event`.
pub fn declaration(event: &str) -> EventDecl {
    EventDecl {
        name: format!("{NAMESPACE}::{}", local_name(event)),
        fields: FIELDS
            .map(|field| EventField::new(field, Type::Entity))
            .to_vec(),
    }
}

/// Tells both ends of `crossing` (`pulsar_solids::CrossingRegistration`).
pub fn crossed(world: &mut World, events: &EventHub, crossing: &Crossing) {
    let Some((entry, exit)) = portals_of(world, &crossing.passage) else {
        return;
    };
    for (name, portal) in [(ENTERED, entry), (EXITED, exit)] {
        publish(events, name, portal, crossing.traveller);
    }
}

fn publish(events: &EventHub, name: &str, portal: Portal, traveller: Entity) {
    let id = match events.register(descriptor(name), EventCategory::Gameplay) {
        Ok(id) => id,
        Err(error) => {
            tracing::warn!(event = name, %error, "portal event could not be registered");
            return;
        }
    };
    for channel in [portal.owner, portal.instance, traveller] {
        let fields = [portal.owner, portal.instance, traveller]
            .map(|entity| DynValue::U64(entity.bits()))
            .to_vec();
        if let Err(error) =
            events.publish_dyn(Channel::Entity(channel.bits()), DynEvent::new(id, fields))
        {
            tracing::warn!(event = name, %error, "portal event was refused");
        }
    }
}

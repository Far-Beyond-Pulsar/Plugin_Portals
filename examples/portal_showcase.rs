//! Portal showcase: moving ends, an opening inside an opening, and three
//! places that share the same coordinates.
//!
//! A court with a doorway that slides and turns. Behind it lies the amber
//! room, and in the amber room's far wall a second doorway leads to the blue
//! room. That second doorway stands still, but its other end circles the blue
//! room's column, so the picture in it turns while its frame does not.
//!
//! Each room is authored about its own zero in a coordinate space of its own
//! (`Renderer::set_coordinate_spaces`), so the amber and the blue room lie at
//! the same coordinates and only the openings tell them apart.
//!
//! ```text
//! portal_showcase                          the loop in a window
//! portal_showcase --output-dir <folder>    eight pictures of the loop, no window
//! ```
//!
//! The pictures (`shot_00.png` to `shot_07.png`, 1280 by 720) are taken at
//! fixed frames of a fixed 1/60 s step, so two runs of one build on one
//! graphics card give the same ones.

mod common;

use common::{
    box_mesh, flush_scene_db, make_material, new_scene_db_with_gpu_mirror, point_light,
    scene_db_handle, spawn_material, spawn_mesh, sphere_mesh,
};
use glam::{Mat4, Vec3};
use helio::{Camera, CoordinateSpace, Renderer, RendererBuilder, RendererConfig};
use helio_mesh_host::StaticObjectComponent;
use helio_pass_portal_cull::{
    chain_set_with_spaces, portal_pose_facing, PortalProjectionBridge, PortalRow, PortalSettings,
    SubLevelContents, SubLevelResolver,
};
use pulsar_scenedb::{Entity, SceneDb, World};
use std::sync::Arc;
use winit::{
    application::ApplicationHandler,
    event::{ElementState, KeyEvent, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

/// Frames of one loop, at [`STEP`] each.
const LOOP: u32 = 240;
const STEP: f32 = 1.0 / 60.0;
/// Pictures taken over one loop, after a whole loop that settles the shadows
/// and the temporal history.
const SHOTS: u32 = 8;
const SIZE: (u32, u32) = (1280, 720);

/// The coordinate-space slots: the court is the world's own.
const COURT: u32 = 0;
const AMBER: u32 = 1;
const BLUE: u32 = 2;
/// Where the two rooms stand in the world, out of the court's sight.
const AMBER_AT: Vec3 = Vec3::new(0.0, -300.0, 0.0);
const BLUE_AT: Vec3 = Vec3::new(0.0, -600.0, 0.0);

/// Every doorway's half width and half height.
const DOOR: [f32; 2] = [1.1, 1.4];
/// Half the width and depth of a room, and its height.
const ROOM: f32 = 4.0;
const ROOM_HEIGHT: f32 = 4.5;

fn main() {
    env_logger::init();
    let args: Vec<String> = std::env::args().collect();
    match args.iter().position(|arg| arg == "--output-dir") {
        Some(at) => {
            let folder = args.get(at + 1).expect("--output-dir <folder>");
            pictures(std::path::Path::new(folder));
        }
        None => {
            let events = EventLoop::new().expect("event loop");
            events.run_app(&mut App(None)).expect("event loop");
        }
    }
}

/// A doorway end: the opening's pose in the space it stands in.
#[derive(Clone, Copy)]
struct End {
    space: u32,
    /// In its own space.
    pose: Mat4,
}

/// The four ends of the two links at `time` (0 to 1 through the loop), each
/// facing the open side it is seen from: court, amber entrance, amber exit,
/// blue.
fn ends(time: f32) -> [End; 4] {
    let turn = time * std::f32::consts::TAU;
    let facing = |position: Vec3, forward: Vec3| {
        portal_pose_facing(position, forward.normalize(), Vec3::Y).transform
    };
    let circling = Vec3::new(turn.sin(), 0.0, turn.cos()) * 3.0;
    [
        // Slides across the court and turns towards the camera, and a little
        // past it.
        End {
            space: COURT,
            pose: facing(
                Vec3::new(1.6 * turn.sin(), DOOR[1], 0.0),
                Vec3::new(0.12 * turn.cos() - 0.25 * turn.sin(), 0.0, 1.0),
            ),
        },
        End {
            space: AMBER,
            pose: facing(Vec3::new(0.0, DOOR[1], ROOM - 0.1), Vec3::NEG_Z),
        },
        End {
            space: AMBER,
            pose: facing(Vec3::new(0.0, DOOR[1], -ROOM + 0.1), Vec3::Z),
        },
        // Goes round the blue room's column and looks at it.
        End {
            space: BLUE,
            pose: facing(circling + Vec3::Y * DOOR[1], -circling),
        },
    ]
}

/// Takes `space` to the world.
fn placement(space: u32) -> Mat4 {
    Mat4::from_translation(match space {
        AMBER => AMBER_AT,
        BLUE => BLUE_AT,
        _ => Vec3::ZERO,
    })
}

/// What the scene is built of, and where the moving parts are.
struct Show {
    renderer: Renderer,
    scene: SceneDb,
    queue: Arc<wgpu::Queue>,
    /// The entities of the four ends.
    portals: [Entity; 4],
    /// Each frame bar, the end it belongs to and its place on it.
    bars: Vec<(Entity, usize, Mat4)>,
    frame: u32,
}

/// Places boxes and balls in one space.
struct Builder<'a> {
    world: &'a mut World,
    cube: Entity,
    ball: Entity,
}

impl Builder<'_> {
    fn colour(&mut self, colour: [f32; 3], glow: f32) -> Entity {
        spawn_material(
            self.world,
            make_material(
                [colour[0], colour[1], colour[2], 1.0],
                0.7,
                0.0,
                colour,
                glow,
            ),
        )
    }

    fn put(&mut self, mesh: Entity, material: Entity, space: u32, place: Mat4) -> Entity {
        let radius = place.x_axis.length_squared()
            + place.y_axis.length_squared()
            + place.z_axis.length_squared();
        let object = common::spawn_object(self.world, mesh, material, place, radius.sqrt())
            .expect("the mesh and the material are resident");
        let mut row = *self
            .world
            .get::<StaticObjectComponent>(object)
            .expect("just inserted");
        row.flags = helio_mesh_api::set_coordinate_space(row.flags, space);
        self.world.insert(object, row);
        object
    }

    fn slab(&mut self, material: Entity, space: u32, centre: Vec3, half: Vec3) -> Entity {
        let place = Mat4::from_translation(centre) * Mat4::from_scale(half);
        self.put(self.cube, material, space, place)
    }

    fn sphere(&mut self, material: Entity, space: u32, centre: Vec3, radius: f32) {
        let place = Mat4::from_translation(centre) * Mat4::from_scale(Vec3::splat(radius));
        self.put(self.ball, material, space, place);
    }

    /// A closed room about its space's zero, lit from its ceiling.
    fn room(&mut self, space: u32, wall: [f32; 3], light: [f32; 3]) {
        let (paint, floor) = (self.colour(wall, 0.0), self.colour([0.45; 3], 0.0));
        let middle = ROOM_HEIGHT * 0.5;
        let wide = Vec3::new(ROOM, 0.05, ROOM);
        self.slab(floor, space, Vec3::Y * -0.05, wide);
        self.slab(paint, space, Vec3::Y * ROOM_HEIGHT, wide);
        for (centre, half) in [
            (Vec3::X * ROOM, Vec3::new(0.05, middle, ROOM)),
            (Vec3::NEG_X * ROOM, Vec3::new(0.05, middle, ROOM)),
            (Vec3::Z * (ROOM + 0.1), Vec3::new(ROOM, middle, 0.05)),
            (Vec3::NEG_Z * (ROOM + 0.1), Vec3::new(ROOM, middle, 0.05)),
        ] {
            self.slab(paint, space, centre + Vec3::Y * middle, half);
        }
        self.lamp(space, Vec3::Y * (ROOM_HEIGHT - 0.7), light, 24.0);
    }

    /// A light belongs to its space, but stands where the space puts it.
    fn lamp(&mut self, space: u32, at: Vec3, colour: [f32; 3], strength: f32) {
        let at = placement(space).transform_point3(at);
        let mut light = point_light(at.to_array(), colour, strength, 14.0);
        light._pad |= space << 23;
        common::spawn_light(self.world, light);
    }
}

impl Show {
    fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        graphics: Option<&mut helio::HelioGraphicsContext<'_>>,
    ) -> Self {
        let mut scene = new_scene_db_with_gpu_mirror(&device, &queue);
        let builder = RendererBuilder::new(
            RendererConfig::new(size.0, size.1, format),
            scene_db_handle(&scene),
        )
        .with_graph(common::preset());
        let mut renderer = match graphics {
            Some(graphics) => builder
                .build_with_graphics_context(graphics)
                .expect("Helio renderer"),
            None => builder.build(device, queue.clone(), size.0, size.1, format),
        };

        let portals = std::array::from_fn(|_| scene.world.spawn());
        let cube = spawn_mesh(&mut scene.world, box_mesh([0.0; 3], [1.0; 3]));
        let ball = spawn_mesh(&mut scene.world, sphere_mesh([0.0; 3], 1.0));
        let mut build = Builder {
            world: &mut scene.world,
            cube,
            ball,
        };

        // The court: open ground, a back wall and two pillars that the first
        // doorway passes in front of.
        let stone = build.colour([0.42, 0.44, 0.48], 0.0);
        let dark = build.colour([0.16, 0.2, 0.26], 0.0);
        build.slab(stone, COURT, Vec3::Y * -0.05, Vec3::new(9.0, 0.05, 9.0));
        build.slab(
            dark,
            COURT,
            Vec3::new(0.0, 3.5, -5.0),
            Vec3::new(9.0, 3.5, 0.1),
        );
        for x in [-3.6, 3.6] {
            build.slab(
                stone,
                COURT,
                Vec3::new(x, 1.6, -2.5),
                Vec3::new(0.35, 1.6, 0.35),
            );
        }
        for x in [-4.0, 4.0] {
            build.lamp(COURT, Vec3::new(x, 4.5, 3.0), [0.85, 0.92, 1.0], 36.0);
        }

        // The amber room: things beside the way to the second doorway.
        build.room(AMBER, [0.85, 0.42, 0.12], [1.0, 0.82, 0.6]);
        let brass = build.colour([0.9, 0.7, 0.3], 0.0);
        for x in [-2.3, 2.3] {
            build.slab(
                brass,
                AMBER,
                Vec3::new(x, 0.5, -1.0),
                Vec3::new(0.4, 0.5, 0.4),
            );
            build.sphere(brass, AMBER, Vec3::new(x, 1.4, -1.0), 0.4);
        }

        // The blue room: a column with a different ball on each side, so that
        // the view from the circling end tells where it stands.
        build.room(BLUE, [0.12, 0.34, 0.8], [0.75, 0.88, 1.0]);
        let white = build.colour([0.85; 3], 0.0);
        build.slab(white, BLUE, Vec3::Y * 1.2, Vec3::new(0.3, 1.2, 0.3));
        for (side, colour) in [
            (Vec3::X, [0.95, 0.15, 0.12]),
            (Vec3::Z, [0.2, 0.85, 0.3]),
            (Vec3::NEG_X, [0.95, 0.85, 0.15]),
            (Vec3::NEG_Z, [0.85, 0.25, 0.9]),
        ] {
            let paint = build.colour(colour, 0.4);
            build.sphere(paint, BLUE, side * 0.75 + Vec3::Y * 1.5, 0.35);
        }

        // A frame of four bars round each doorway, which goes with it. The
        // circling end has none: it would stand in its own way.
        let trim = [[0.95, 0.95, 0.9], [0.3, 0.2, 0.12], [0.95, 0.95, 0.9]];
        let mut bars = Vec::new();
        for (end, colour) in trim.into_iter().enumerate() {
            let paint = build.colour(colour, 0.25);
            let [x, y] = DOOR;
            for (centre, half) in [
                (Vec3::new(x + 0.08, 0.0, 0.0), Vec3::new(0.08, y, 0.08)),
                (Vec3::new(-x - 0.08, 0.0, 0.0), Vec3::new(0.08, y, 0.08)),
                (
                    Vec3::new(0.0, y + 0.08, 0.0),
                    Vec3::new(x + 0.16, 0.08, 0.08),
                ),
            ] {
                let on_end = Mat4::from_translation(centre) * Mat4::from_scale(half);
                let End { space, pose } = ends(0.0)[end];
                let bar = build.put(cube, paint, space, pose * on_end);
                bars.push((bar, end, on_end));
            }
        }

        renderer.set_coordinate_spaces(&[AMBER, BLUE].map(|space| CoordinateSpace {
            matrix: placement(space),
            owner: Some(u64::from(space)),
        }));
        renderer.set_feature_live(helio::AmbientLight {
            color: [0.8, 0.88, 1.0],
            intensity: 0.12,
        });
        renderer.set_clear_color([0.02, 0.03, 0.05, 1.0]);
        // The loop's own clock: a slow frame changes nothing in a picture.
        renderer.set_frame_delta_override(Some(STEP));
        Self {
            renderer,
            scene,
            queue,
            portals,
            bars,
            frame: 0,
        }
    }

    /// Moves the ends to the next frame of the loop and publishes their
    /// chains.
    fn step(&mut self) {
        let time = (self.frame % LOOP) as f32 / LOOP as f32;
        self.frame += 1;
        let ends = ends(time);
        for &(bar, end, on_end) in &self.bars {
            let row = *self
                .scene
                .world
                .get::<StaticObjectComponent>(bar)
                .expect("the bars stay");
            let place = ends[end].pose * on_end;
            let mut bounds = row.bounds;
            bounds[..3].copy_from_slice(&place.w_axis.truncate().to_array());
            let moved = StaticObjectComponent::from(
                helio_mesh_api::StaticObjectRow::from(row).with_transform(place, bounds),
            );
            self.scene.world.insert(bar, moved);
        }
        flush_scene_db(&self.scene, &self.queue);

        let world_pose = |end: usize| placement(ends[end].space) * ends[end].pose;
        let rows = [(0, 1), (1, 0), (2, 3), (3, 2)].map(|(end, peer)| {
            let row = PortalRow::new(Some(self.portals[peer]), world_pose(end), DOOR);
            (self.portals[end], row)
        });
        let mut resolver = SubLevelResolver::new();
        resolver.insert_sublevel(0, SubLevelContents::new([], rows));
        let frame = PortalProjectionBridge::new(PortalSettings::default().max_chain_depth)
            .expect("the default depth")
            .build(&resolver)
            .expect("both links are complete");
        let end_of = |entity| self.portals.iter().position(|&portal| portal == entity);
        let chains = chain_set_with_spaces(
            &frame,
            |entity| end_of(entity).map(|end| world_pose(end).as_dmat4()),
            |entity| end_of(entity).map_or(COURT, |end| ends[end].space),
        );
        self.renderer
            .set_scene_payload(&helio_portal_api::PORTAL_CHAIN_SET, Arc::new(chains));
    }

    fn camera(size: (u32, u32)) -> Camera {
        Camera::perspective_look_at(
            Vec3::new(0.0, 1.8, 5.2),
            Vec3::new(0.0, 1.45, 0.0),
            Vec3::Y,
            std::f32::consts::FRAC_PI_4,
            size.0 as f32 / size.1.max(1) as f32,
            0.05,
            200.0,
        )
    }
}

/// A device a picture is drawn with, or none where there is no adapter. A
/// rejected GPU call panics.
fn device() -> Option<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
    let instance = wgpu::Instance::new(helio_core::wgpu_instance_descriptor().with_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("Portal showcase"),
        required_features: helio::required_wgpu_features(adapter.features()),
        required_limits: helio::required_wgpu_limits(adapter.limits()),
        experimental_features: helio::required_experimental_features(adapter.features()),
        ..Default::default()
    }))
    .expect("device");
    device.on_uncaptured_error(Arc::new(|error: wgpu::Error| panic!("[gpu] {error}")));
    Some((Arc::new(device), Arc::new(queue)))
}

/// The texture a picture is drawn into.
fn picture_target(device: &wgpu::Device, size: (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Portal showcase picture"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Saves [`SHOTS`] pictures of the second loop into `folder`.
fn pictures(folder: &std::path::Path) {
    std::fs::create_dir_all(folder).expect("create the output folder");
    let (device, queue) = device().expect("a graphics adapter");
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut show = Show::new(device.clone(), queue.clone(), SIZE, format, None);
    let target = picture_target(&device, SIZE);
    let view = target.create_view(&Default::default());
    let camera = Show::camera(SIZE);
    for frame in 0..LOOP * 2 {
        show.step();
        show.renderer.render(&camera, &view).expect("frame");
        if frame >= LOOP && (frame - LOOP).is_multiple_of(LOOP / SHOTS) {
            let shot = (frame - LOOP) / (LOOP / SHOTS);
            let path = folder.join(format!("shot_{shot:02}.png"));
            common::save_picture(&device, &queue, &target, &path);
        }
    }
}

struct Open {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    show: Show,
}

struct App(Option<Open>);

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.0.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("Helio: portal showcase")
            .with_resizable(false)
            .with_inner_size(winit::dpi::PhysicalSize::new(SIZE.0, SIZE.1));
        let window = Arc::new(events.create_window(attributes).expect("window"));
        let size = window.inner_size();
        let size = (size.width.max(1), size.height.max(1));
        let mut graphics = pollster::block_on(helio::HelioGraphicsContext::new(
            window.clone(),
            size.0,
            size.1,
            helio::HelioGraphicsConfig {
                application_name: "Portal showcase".into(),
                ..Default::default()
            },
        ))
        .expect("Helio graphics context");
        let (device, queue) = (graphics.device.clone(), graphics.queue.clone());
        let format = graphics.surface_config.format;
        let show = Show::new(device, queue, size, format, Some(&mut graphics));
        self.0 = Some(Open {
            window,
            surface: graphics.surface,
            show,
        });
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.0 else { return };
        match event {
            WindowEvent::CloseRequested
            | WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        state: ElementState::Pressed,
                        physical_key: PhysicalKey::Code(KeyCode::Escape),
                        ..
                    },
                ..
            } => events.exit(),
            WindowEvent::RedrawRequested => {
                let size = open.window.inner_size();
                let camera = Show::camera((size.width, size.height));
                open.show.step();
                if let Err(error) = open
                    .show
                    .renderer
                    .render_window_frame(&camera, &open.surface)
                {
                    log::error!("Render error: {error:?}");
                }
                open.window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(open) = &self.0 {
            open.window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_SIZE: (u32, u32) = (320, 180);

    /// The columns of the texels whose linear colour is `wanted`.
    fn columns(picture: &[u8], wanted: impl Fn([f32; 3]) -> bool) -> Vec<u32> {
        let linear = |byte: u8| (f32::from(byte) / 255.0).powf(2.2);
        picture
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| wanted([linear(p[0]), linear(p[1]), linear(p[2])]))
            .map(|(index, _)| index as u32 % TEST_SIZE.0)
            .collect()
    }

    /// The amber room's paint and the blue room's. Nothing in the court is as
    /// strongly coloured.
    fn amber([r, g, b]: [f32; 3]) -> bool {
        r > 0.08 && r > 1.3 * g && r > 3.0 * b
    }

    fn blue([r, g, b]: [f32; 3]) -> bool {
        b > 0.08 && b > 1.3 * g && b > 3.0 * r
    }

    /// The showcase runs unattended: the first doorway shows the amber room
    /// where the doorway has slid to, the doorway inside it shows the blue
    /// room, and neither room is seen anywhere else.
    #[test]
    fn the_rooms_are_seen_through_the_doorway_wherever_it_slides() {
        let Some((device, queue)) = device() else {
            eprintln!("skipping: no GPU adapter available");
            return;
        };
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut show = Show::new(device.clone(), queue.clone(), TEST_SIZE, format, None);
        let target = picture_target(&device, TEST_SIZE);
        let view = target.create_view(&Default::default());
        let camera = Show::camera(TEST_SIZE);
        let half = TEST_SIZE.0 / 2;
        // A quarter of a loop the doorway is at its right end, at three
        // quarters at its left end.
        let mut frame = 0;
        for (shot, right) in [(LOOP / 4, true), (LOOP * 3 / 4, false)] {
            while frame <= shot {
                show.step();
                show.renderer.render(&camera, &view).expect("frame");
                frame += 1;
            }
            let picture = common::read_picture(&device, &queue, &target);
            for (name, room, least) in [
                ("amber", columns(&picture, amber), 500),
                ("blue", columns(&picture, blue), 40),
            ] {
                let elsewhere = room.iter().filter(|&&x| (x < half) == right).count();
                assert!(
                    room.len() > least,
                    "frame {shot}: {} texels of the {name} room",
                    room.len()
                );
                assert!(
                    elsewhere <= 4,
                    "frame {shot}: {elsewhere} texels of the {name} room beside the doorway"
                );
            }
        }
    }
}

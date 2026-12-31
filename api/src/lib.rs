//! The portals' public contract: what a portal shows, as other kinds draw it.
//!
//! A portal is not a view. It is a rigid map between places (a transition
//! between coordinate spaces), and what it shows is drawn into the frame's
//! own G-buffer and depth as more occurrences of each drawer's content, with
//! the drawer's own program: no second camera, no extra target, no
//! per-portal pass, no composite. A **chain** is a route through up to a few
//! openings (a portal seen through a portal); its maps compose into one
//! matrix, `content_to_drawn`, so a drawer projects its content once with
//! the frame's camera.
//!
//! - A host publishes the frame's chains as [`PortalChainSet`] under
//!   [`PORTAL_CHAIN_SET`] (the openings it pairs and projects, and every
//!   route through them up to its depth and count settings). Absent or
//!   empty, there is nothing to draw through and no portal pass runs.
//! - The portals' chains pass keeps the routes the camera can see this
//!   frame, uploads them as [`GpuPortalChain`]s with their
//!   [`GpuPortalStage`]s ([`PORTAL_CHAINS`], [`PORTAL_STAGES`],
//!   [`PORTAL_CHAIN_COUNT`]) and publishes each chain's drawn-to-content map
//!   as its remap (`helio_frame_api::lighting::VIEW_REMAPS`), so the
//!   lighting shades a chain's surfaces in their own world.
//! - The portals' mask pass, after the direct drawers ([`MASK_ORDER`]),
//!   stamps each visible outermost opening into [`PORTAL_MASK`] and clears
//!   the depth behind it.
//! - Each drawer then draws its content through the live chains
//!   ([`OCCURRENCE_ORDER`]), clipping with [`PORTAL_CHAIN_SNIPPET`] and
//!   tagging what it draws with the chain's remap; a drawer that culls
//!   against the depth those left draws at [`OCCLUDED_OCCURRENCE_ORDER`].
//!   [`PORTAL_CHAIN_VOLUMES`] bounds what each chain shows, for drawers
//!   that look their content up in a tree.
//! - A drawer that lights and blends what it draws (glass, sprites, water)
//!   reads each chain as a camera of its own instead ([`PORTAL_VIEWS`]): one
//!   that stands in the content's world and projects as the frame's does, so
//!   its program draws there unchanged and its depths are the frame's. It
//!   keeps the fragments [`PORTAL_SHOWS_SNIPPET`] says.

use glam::{DMat4, DVec3, Vec2};
use helio_core::graph::ports::{Buffer, Contract, Layout, Texture, Value};

/// The frame's portal chains, as a host publishes them ([`PORTAL_CHAIN_SET`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PortalChainSet {
    /// The openings the chains pass through.
    pub openings: Vec<PortalOpening>,
    /// Every route through them, shallowest first.
    pub chains: Vec<PortalRoute>,
}

impl PortalChainSet {
    pub fn is_empty(&self) -> bool {
        self.chains.is_empty()
    }

    /// Map a movement segment through linked apertures in its current space.
    /// Positions are relative to the same origin as the published openings.
    pub fn traverse(
        &self,
        mut start: DVec3,
        mut end: DVec3,
        mut space: u32,
    ) -> Option<(DVec3, glam::DQuat, u32)> {
        let mut rotation = glam::DQuat::IDENTITY;
        let mut crossed = false;
        // This bounds work for a long segment crossing a cyclic network.
        for _ in 0..16 {
            let hit = self
                .openings
                .iter()
                .filter(|opening| opening.source_space == space)
                .filter_map(|opening| {
                    let local = opening.transform.inverse();
                    let a = local.transform_point3(start);
                    let b = local.transform_point3(end);
                    if a.z >= 0.0 || b.z < 0.0 || b.z <= a.z {
                        return None;
                    }
                    let t = -a.z / (b.z - a.z);
                    let point = a.lerp(b, t);
                    (point.x.abs() <= f64::from(opening.half_extent.x)
                        && point.y.abs() <= f64::from(opening.half_extent.y))
                    .then_some((t, opening))
                })
                .min_by(|(a, _), (b, _)| a.total_cmp(b));
            let Some((t, opening)) = hit else { break };
            let map = opening.content_to_drawn.inverse();
            start = map.transform_point3(start.lerp(end, t));
            end = map.transform_point3(end);
            rotation = (glam::DQuat::from_mat4(&map) * rotation).normalize();
            space = opening.destination_space;
            crossed = true;
        }
        crossed.then_some((end, rotation, space))
    }
}

/// One opening (a portal surface seen from its front).
///
/// Its pose and map are f64, relative to the frame's world origin: a route's
/// maps compose in f64 and become f32 once, where the chains are uploaded, so
/// a portal pair kilometres apart (or far from the origin) does not lose the
/// precision the composition needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortalOpening {
    /// The opening's pose (frame space): local Z negative on the side it is
    /// seen from, positive beyond.
    pub transform: DMat4,
    /// Half its extent in local X/Y.
    pub half_extent: Vec2,
    /// What it shows to where it shows it: the rigid map placing the place
    /// beyond its partner behind this opening.
    pub content_to_drawn: DMat4,
    /// The authored coordinate-space slots of the opening and its partner.
    pub source_space: u32,
    pub destination_space: u32,
}

/// One route through the openings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortalRoute {
    /// Stable while the route exists: its previous frame's map is kept
    /// under it (motion vectors).
    pub key: u64,
    /// Indices into [`PortalChainSet::openings`], outermost (seen directly)
    /// first.
    pub openings: Vec<u32>,
}

/// The payload a host publishes the frame's chains under.
pub const PORTAL_CHAIN_SET: helio_core::PayloadContract<PortalChainSet> =
    helio_core::PayloadContract::new("portal_chain_set");

/// The chains published in `scene` this frame, if any.
pub fn portal_chain_set(
    scene: &helio_core::SceneBufferProjection,
) -> Option<std::sync::Arc<PortalChainSet>> {
    scene
        .payload(&PORTAL_CHAIN_SET)
        .filter(|set| !set.is_empty())
}

/// One live chain on the GPU (the snippet's `GpuPortalChain`, 160 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPortalChain {
    pub content_to_drawn: [f32; 16],
    pub prev_content_to_drawn: [f32; 16],
    pub first_stage: u32,
    pub stage_count: u32,
    pub first_hole: u32,
    pub hole_count: u32,
    /// The outermost opening's id ([`PORTAL_MASK`] holds `opening + 1`).
    pub opening: u32,
    /// The chain's remap: its index in [`PORTAL_CHAINS`] and in
    /// `helio_frame_api::lighting::VIEW_REMAPS`.
    pub remap: u32,
    pub source_space: u32,
    pub destination_space: u32,
}

/// One opening as a chain sees it (the snippet's `GpuPortalStage`, 96
/// bytes): a stage of the chain, or a hole of it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPortalStage {
    /// The chain's content to the opening's frame.
    pub content_to_local: [f32; 16],
    /// The camera in the opening's frame (xyz).
    pub eye: [f32; 4],
    /// The opening's half extent (xy).
    pub half_extent: [f32; 4],
}

/// What a chain can show, as half-spaces in its content's own world (the
/// snippet's `GpuPortalVolume`, 176 bytes): the camera's frustum mapped back
/// through the chain, the four sides of the pyramid from the camera's place
/// in the content through the chain's deepest opening, and that opening's
/// plane. A drawer culls its content per chain against it (bounds in the
/// content's world); what passes may still be clipped per fragment.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPortalVolume {
    /// `xyz` the inward normal, `w` the offset: a point `p` is inside where
    /// `dot(xyz, p) + w >= 0`.
    pub planes: [[f32; 4]; PORTAL_VOLUME_PLANES],
    pub plane_count: u32,
    pub _pad: [u32; 3],
}

/// The planes of a [`GpuPortalVolume`].
pub const PORTAL_VOLUME_PLANES: usize = 10;

const fn rows<R>(name: &'static str, id: &'static str) -> Contract<Buffer> {
    Contract::buffer(
        name,
        Layout {
            id,
            stride: std::mem::size_of::<R>() as u64,
        },
    )
}

/// The live chains' volumes: a storage buffer of [`GpuPortalVolume`], a row
/// per row of [`PORTAL_CHAINS`].
pub const PORTAL_CHAIN_VOLUMES: Contract<Buffer> =
    rows::<GpuPortalVolume>("portal_chain_volumes", "helio.portal_volume");

/// The live chains: a storage buffer of [`GpuPortalChain`], published by the
/// portals' chains pass.
pub const PORTAL_CHAINS: Contract<Buffer> =
    rows::<GpuPortalChain>("portal_chains", "helio.portal_chain");
/// Their stages and holes: a storage buffer of [`GpuPortalStage`].
pub const PORTAL_STAGES: Contract<Buffer> =
    rows::<GpuPortalStage>("portal_stages", "helio.portal_stage");
/// What the frame's own view and each live chain are drawn from: a storage
/// buffer of `helio_core::GpuCameraUniforms`, the frame's camera first and
/// chain `i`'s at row `i + 1` ([`view_through`]). Bound in place of the frame's
/// cameras, with the shader's `helio_view` set to the row.
pub const PORTAL_VIEWS: Contract<Buffer> =
    rows::<helio_core::GpuCameraUniforms>("portal_views", "helio.camera");
/// How many chains are live this frame (the rows of [`PORTAL_CHAINS`]).
pub const PORTAL_CHAIN_COUNT: Contract<Value<u32>> =
    Contract::<Value<u32>>::value("portal_chain_count", "helio.portal_count").with_blank();

/// A live chain as the CPU sees it: what a drawer with CPU-side work per eye
/// (residency around the camera) needs of each row of [`PORTAL_CHAINS`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveChain {
    /// The route's key ([`PortalRoute::key`]): stable while the route lives.
    pub key: u64,
    /// Openings deep (1: seen directly through one opening).
    pub depth: u32,
    /// The authored frame slot of the last opening's destination.
    pub destination_space: u32,
    /// The content's world to the drawn (frame) space.
    pub content_to_drawn: glam::Mat4,
    /// The camera in the content's world (frame space there).
    pub content_eye: glam::Vec3,
}

/// This frame's live chains, in the order of [`PORTAL_CHAINS`] (row `i` is
/// chain `i`), shallowest first.
pub const PORTAL_LIVE_CHAINS: Contract<Value<Vec<LiveChain>>> =
    Contract::<Value<Vec<LiveChain>>>::value("portal_live_chains", "helio.portal_live_chains")
        .with_blank();
/// The aperture mask at the frame's internal size. R is `opening + 1`
/// where an outermost opening is visible, and G holds the bitcast reversed-Z
/// depth of that opening's plane. Both channels are zero elsewhere.
///
/// It is the frame's medium opening ([`helio_frame_api::media::OPENING`]): one
/// column, which the media composite ends the camera's media at.
pub const PORTAL_MASK: Contract<Texture> = helio_frame_api::media::OPENING;
pub const PORTAL_MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Uint;

/// A zero-initialized stand-in for consumers in frames with no aperture mask.
pub fn empty_aperture_mask(device: &wgpu::Device) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("No Visible Apertures"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PORTAL_MASK_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

/// The G-buffer draw order of the portals' mask: after every drawer of the
/// direct view (the meshes open the phase; foliage, virtual geometry and
/// voxel terrain draw at 20 to 40), before the drawers' occurrences.
pub const MASK_ORDER: i32 = 60;

/// The debug view id of the portal diagnostics: the overlay pass advertises
/// it and the editor's portal overlay is shown by it.
pub const PORTAL_DEBUG_VIEW: u32 = 53;
/// The G-buffer draw order of what drawers draw through chains: after the
/// mask, before the screen-space drawers that change what is drawn (decals,
/// 100), which then change a chain's surfaces too.
pub const OCCURRENCE_ORDER: i32 = 70;
/// The G-buffer draw order of occurrences that cull against the depth the
/// others left (a GPU-driven drawer with its own occlusion pyramid of the
/// frame's depth, such as virtual geometry): after [`OCCURRENCE_ORDER`], so
/// what the classic occurrences drew occludes them.
pub const OCCLUDED_OCCURRENCE_ORDER: i32 = 75;

/// The most chains a frame can draw through: one remap each.
pub const MAX_CHAINS: u32 = helio_frame_api::lighting::VIEW_REMAP_CHAINS as u32;

/// The WGSL of [`GpuPortalChain`] and [`GpuPortalStage`] and the tests a
/// drawer clips with (`//!use portal_chain`).
pub const PORTAL_CHAIN_SNIPPET: helio_core::shader::ShaderSnippet =
    helio_core::wgsl_snippet!("//!use portal_chain", "portal_chain.wgsl");

/// The tests a lit or blended drawer keeps its fragments by (`//!use
/// portal_shows`), which binds the chains, their stages and the mask.
pub const PORTAL_SHOWS_SNIPPET: helio_core::shader::ShaderSnippet =
    helio_core::wgsl_snippet!("//!use portal_shows", "portal_shows.wgsl");
/// The same marker for a device without room for them: it draws nothing
/// through portals.
pub const PORTAL_SHOWS_ALL_SNIPPET: helio_core::shader::ShaderSnippet =
    helio_core::wgsl_snippet!("//!use portal_shows", "portal_shows_all.wgsl");

/// The storage buffers of [`PORTAL_SHOWS_SNIPPET`]'s bindings.
pub const SHOWS_STORAGE_BUFFERS: u32 = 2;
/// The sampled textures of [`PORTAL_SHOWS_SNIPPET`]'s bindings.
pub const SHOWS_SAMPLED_TEXTURES: u32 = 1;

/// `camera` as it stands in the world that `content_to_drawn` (rigid) shows:
/// what it sees there lies on the screen, and in depth, where the frame draws
/// it. `previous` is the map a frame ago; `space` the content's coordinate
/// space, whose content alone it sees.
pub fn view_through(
    camera: &helio_core::GpuCameraUniforms,
    content_to_drawn: DMat4,
    previous: DMat4,
    space: u32,
) -> helio_core::GpuCameraUniforms {
    let matrix = |cols: &[f32; 16]| glam::Mat4::from_cols_array(cols).as_dmat4();
    let to_content = content_to_drawn.inverse();
    let view = matrix(&camera.view) * content_to_drawn;
    let view_proj = matrix(&camera.proj) * view;
    let [x, y, z, near] = camera.position_near;
    let eye = to_content
        .transform_point3(DVec3::new(x.into(), y.into(), z.into()))
        .as_vec3();
    let [x, y, z, far] = camera.forward_far;
    let forward = to_content
        .transform_vector3(DVec3::new(x.into(), y.into(), z.into()))
        .as_vec3();
    let plane = content_to_drawn.transpose() * glam::Vec4::from(camera.clip_plane).as_dvec4();
    helio_core::GpuCameraUniforms {
        view: view.as_mat4().to_cols_array(),
        view_proj: view_proj.as_mat4().to_cols_array(),
        inv_view_proj: (to_content * matrix(&camera.inv_view_proj))
            .as_mat4()
            .to_cols_array(),
        position_near: eye.extend(near).to_array(),
        forward_far: forward.extend(far).to_array(),
        prev_view_proj: (matrix(&camera.prev_view_proj) * previous)
            .as_mat4()
            .to_cols_array(),
        clip_plane: plane.as_vec4().to_array(),
        ..*camera
    }
    .with_coordinate_space(Some(space))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_crosses_at_the_aperture_and_keeps_the_remaining_motion() {
        let target = DVec3::new(1.0e9, 25.0, 0.0);
        let travel = DMat4::from_translation(target) * DMat4::from_rotation_y(std::f64::consts::PI);
        for destination in [4, 9] {
            let set = PortalChainSet {
                openings: vec![PortalOpening {
                    transform: DMat4::IDENTITY,
                    half_extent: Vec2::ONE,
                    content_to_drawn: travel.inverse(),
                    source_space: 4,
                    destination_space: destination,
                }],
                chains: Vec::new(),
            };
            // The endpoint is outside the opening. The swept segment hits it.
            let start = DVec3::new(-3.0, 0.0, -2.0);
            let end = DVec3::new(3.0, 0.0, 2.0);
            let (position, rotation, space) = set.traverse(start, end, 4).unwrap();
            assert!(position.abs_diff_eq(travel.transform_point3(end), 1e-6));
            assert!((rotation * DVec3::Z).abs_diff_eq(DVec3::NEG_Z, 1e-9));
            assert_eq!(space, destination);
            assert!(set.traverse(start, end, 0).is_none());
            assert!(set.traverse(end, start, 4).is_none());
            assert!(set
                .traverse(start + DVec3::Y * 2.0, end + DVec3::Y * 2.0, 4)
                .is_none());
        }
    }

    /// A chain's view puts content where the chain draws it, at the depth it
    /// has there, and its inverse leads back into the content's world.
    #[test]
    fn a_view_through_a_chain_projects_as_the_frame_draws() {
        let map =
            DMat4::from_translation(DVec3::new(-40.0, 3.0, 7.0)) * DMat4::from_rotation_y(2.0);
        let (eye, near) = (glam::Vec3::new(1.0, 2.0, 5.0), 0.1);
        let look = glam::camera::rh::view::look_at_mat4(eye, glam::Vec3::ZERO, glam::Vec3::Y);
        let proj = helio_core::depth::perspective(1.0, 1.5, near);
        let camera = helio_core::GpuCameraUniforms::new(
            look,
            proj,
            eye,
            near,
            100.0,
            3,
            [0.0; 2],
            proj * look,
        );
        let seen = view_through(&camera, map, map, 4);
        assert_eq!(seen.coordinate_space(), Some(4));
        let content = DVec3::new(41.0, -2.0, -9.0);
        let matrix = |cols: &[f32; 16]| glam::Mat4::from_cols_array(cols);
        let drawn = matrix(&camera.view_proj) * map.transform_point3(content).as_vec3().extend(1.0);
        let there = matrix(&seen.view_proj) * content.as_vec3().extend(1.0);
        assert!(drawn.abs_diff_eq(there, 1e-4), "{drawn} {there}");
        let before = matrix(&seen.prev_view_proj) * content.as_vec3().extend(1.0);
        assert!(drawn.abs_diff_eq(before, 1e-4), "{drawn} {before}");
        let back = matrix(&seen.inv_view_proj) * (there / there.w);
        assert!((back.truncate() / back.w).abs_diff_eq(content.as_vec3(), 1e-3));
        let eye_there = glam::Vec4::from(seen.position_near).truncate().as_dvec3();
        assert!(map
            .transform_point3(eye_there)
            .abs_diff_eq(eye.as_dvec3(), 1e-5));
    }

    /// The rows match their WGSL: naga's layout of the snippet's structs is
    /// the Rust structs' size, member for member.
    #[test]
    fn rows_match_their_wgsl() {
        assert_eq!(std::mem::size_of::<GpuPortalChain>(), 160);
        assert_eq!(std::mem::size_of::<GpuPortalStage>(), 96);
        assert_eq!(std::mem::size_of::<GpuPortalVolume>(), 176);
        let module = naga::front::wgsl::parse_str(PORTAL_CHAIN_SNIPPET.source).expect("parses");
        let mut layouter = naga::proc::Layouter::default();
        layouter.update(module.to_ctx()).expect("lays out");
        for (name, size) in [
            ("GpuPortalChain", std::mem::size_of::<GpuPortalChain>()),
            ("GpuPortalStage", std::mem::size_of::<GpuPortalStage>()),
            ("GpuPortalVolume", std::mem::size_of::<GpuPortalVolume>()),
        ] {
            let (handle, _) = module
                .types
                .iter()
                .find(|(_, ty)| ty.name.as_deref() == Some(name))
                .expect("declared");
            assert_eq!(layouter[handle].size as usize, size, "{name}");
        }
    }
}

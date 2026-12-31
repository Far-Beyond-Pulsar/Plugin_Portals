// Which fragments a drawer that lights and blends what it draws keeps, in the
// frame's own view and through portals (`helio_portal_api::PORTAL_SHOWS_SNIPPET`,
// marker `portal_shows`; needs `portal_chain` and the prelude). The drawer
// binds `PORTAL_VIEWS` as its `cameras` and declares `portal_chains`,
// `portal_stages` and `portal_mask`. View 0 is the frame's own, view `i + 1`
// what chain `i` shows, as a camera that stands in the content's world.

/// Whether view `view` shows a fragment at `pixel` and `depth` (as the depth
/// buffer stores it) whose point is `p`, in the view's own world. The frame's
/// own shows what is in front of an opening, or beside it: the depth behind
/// one is the content's, which would let what stands behind the portal show in
/// it.
fn portal_view_shows(view: u32, p: vec3<f32>, pixel: vec2<i32>, depth: f32) -> bool {
    let aperture = textureLoad(portal_mask, pixel, 0).rg;
    if view == 0u {
        return aperture.r == 0u || depth >= bitcast<f32>(aperture.g);
    }
    let chain = portal_chains[view - 1u];
    if !portal_outer_shows(chain, portal_stages[chain.first_stage], p, aperture.r) { return false; }
    for (var s = 1u; s < chain.stage_count; s += 1u) {
        if !portal_stage_shows(portal_stages[chain.first_stage + s], p) { return false; }
    }
    for (var h = 0u; h < chain.hole_count; h += 1u) {
        if portal_hole_covers(portal_stages[chain.first_hole + h], p) { return false; }
    }
    return true;
}

/// Where the sight line from `eye`, the view's, to the point `p` comes into the
/// view's world: at the eye itself in the frame's own, else in the opening
/// that leads there.
fn portal_view_enters(view: u32, eye: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    if view == 0u { return eye; }
    let chain = portal_chains[view - 1u];
    let opening = portal_stages[chain.first_stage + max(chain.stage_count, 1u) - 1u];
    let before = max(-opening.eye.z, 0.0);
    let beyond = max((opening.content_to_local * vec4<f32>(p, 1.0)).z, 0.0);
    return mix(eye, p, before / max(before + beyond, 1.0e-6));
}

/// How far into the view (metres) the frame's media reach before a fragment
/// `view_z` metres in: through a portal they end at its opening.
fn portal_media_depth(view: u32, pixel: vec2<i32>, view_z: f32) -> f32 {
    if view == 0u { return view_z; }
    let opening = bitcast<f32>(textureLoad(portal_mask, pixel, 0).g);
    return min(view_z, helio_view_depth(cameras[0].proj, opening));
}

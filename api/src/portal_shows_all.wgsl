// `portal_shows` for a drawer without room for the portals' bindings: it draws
// the frame's own view alone, whole.
fn portal_view_shows(view: u32, p: vec3<f32>, pixel: vec2<i32>, depth: f32) -> bool {
    return true;
}

fn portal_view_enters(view: u32, eye: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    return eye;
}

fn portal_media_depth(view: u32, pixel: vec2<i32>, view_z: f32) -> f32 {
    return view_z;
}

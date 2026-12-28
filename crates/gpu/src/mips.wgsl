// Half of a picture, for things that are far away.
@group(0) @binding(0) var smooth_sampler: sampler;
@group(0) @binding(1) var picture: texture_2d<f32>;

struct Point { @builtin(position) position: vec4f, @location(0) uv: vec2f }

@vertex
fn corner(@builtin(vertex_index) i: u32) -> Point {
    // One triangle that covers everything.
    let uv = vec2f(f32((i << 1) & 2), f32(i & 2));
    return Point(vec4f(uv.x * 2 - 1, 1 - uv.y * 2, 0, 1), uv);
}
@fragment
fn pixel(in: Point) -> @location(0) vec4f {
    return textureSampleLevel(picture, smooth_sampler, in.uv, 0);
}

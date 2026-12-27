// The same as crates/mac/native/scene.metal, line by line where possible.
// All pixels of a draw take the same branches, so slopes are well defined.
diagnostic(off, derivative_uniformity);

struct Light { place: vec4f, color: vec4f }
struct View {
    camera: mat4x4f,
    eye: vec4f, fog: vec4f, sun: vec4f, sun_color: vec4f, ambient: vec4f, area: vec4f,
    // Place and reach, then colour. The last part of eye says how many.
    lights: array<Light, 16>,
}
struct Draw {
    buffer: u32, first: u32, count: u32, texture: u32, light: u32, mode: u32, blend: u32, view: u32,
    color: vec4f,
    place: array<vec4f, 3>,
    clip: vec4f,
}
@group(0) @binding(0) var<storage, read> views: array<View>;
@group(0) @binding(1) var<storage, read> draws: array<Draw>;
@group(0) @binding(2) var tiled: sampler;
@group(0) @binding(3) var edge: sampler;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var baked: texture_2d<f32>;

const SCREEN = 1u;
const LIT = 2u;
const FOG = 4u;
const WEIGHTED = 16u;
const FADES = 32u;
const BAKED = 64u;
const CLAMPED = 2048u;
const REFLECTS = 4096u;

struct Vertex {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) light: vec2f,
    @location(4) color: vec4f,
}
struct Point {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) light: vec2f,
    @location(2) color: vec4f,
    @location(3) normal: vec3f,
    @location(4) delta: vec3f,
    @location(5) @interpolate(flat) number: u32,
}

@vertex
fn corner(v: Vertex, @builtin(instance_index) number: u32) -> Point {
    let draw = &draws[number];
    let view = &views[(*draw).view];
    var out: Point;
    out.number = number;
    out.uv = v.uv;
    out.light = v.light;
    out.color = v.color * (*draw).color;
    let p = vec4f(v.position, 1);
    let n = vec4f(v.normal, 0);
    if ((*draw).mode & SCREEN) != 0 {
        out.position = vec4f(p.x / (*view).area.z * 2 - 1, 1 - p.y / (*view).area.w * 2, 0, 1);
        return out;
    }
    let place = (*draw).place;
    let world = vec3f(dot(place[0], p), dot(place[1], p), dot(place[2], p));
    out.normal = vec3f(dot(place[0], n), dot(place[1], n), dot(place[2], n));
    out.delta = world - (*view).eye.xyz;
    out.position = (*view).camera * vec4f(world, 1);
    return out;
}

// What shots and the like add to the light of the sun.
fn lamps(number: u32, delta: vec3f, normal: vec3f) -> vec3f {
    let view = &views[number];
    var sum = vec3f(0);
    for (var i = 0; i < i32((*view).eye.w); i++) {
        let light = (*view).lights[i];
        let way = light.place.xyz - (*view).eye.xyz - delta;
        let far = length(way);
        // Surfaces that face it nearly sideways still get most of it.
        let faces = saturate(dot(normal, way) / max(far, 0.01) * 4);
        sum += light.color.rgb * faces * saturate(1 - far / light.place.w);
    }
    return sum;
}

@fragment
fn pixel(in: Point) -> @location(0) vec4f {
    let mode = draws[in.number].mode;
    let number = draws[in.number].view;
    let view = &views[number];
    var texel: vec4f;
    if (mode & CLAMPED) != 0 {
        texel = textureSampleLevel(picture, edge, in.uv, 0);
    } else {
        texel = textureSample(picture, tiled, in.uv);
    }
    let shine = texel.a;
    if (mode & WEIGHTED) != 0 { texel.a = 1; }
    var color = texel * in.color;
    let length2 = dot(in.normal, in.normal);
    var sun = 0.0;
    if length2 > 0 { sun = saturate(-dot(in.normal, (*view).sun.xyz) / sqrt(length2)); }
    let sunlight = (*view).ambient.rgb + sun * (*view).sun_color.rgb;
    var more = vec3f(0);
    if (mode & (BAKED | LIT)) != 0 {
        // Buildings have no normals of their own.
        var normal = in.normal;
        if !(length2 > 0) {
            let side = cross(dpdx(in.delta), dpdy(in.delta));
            normal = select(side, -side, dot(side, in.delta) > 0);
        }
        more = lamps(number, in.delta, normal / max(length(normal), 1e-9));
    }
    if (mode & BAKED) != 0 {
        let light = textureSampleLevel(baked, edge, in.light, 0).rgb;
        color = vec4f(color.rgb * saturate(more + light + select(vec3f(0), sunlight, length2 > 0)), color.a);
    } else if (mode & LIT) != 0 {
        color = vec4f(color.rgb * saturate(more + sunlight), color.a);
    }
    if (mode & REFLECTS) != 0 {
        // The picture is what a mirror ball would show from here.
        let camera = transpose((*view).camera);
        let way = reflect(normalize(in.delta), in.normal / max(sqrt(length2), 1e-9));
        let r = vec3f(dot(way, normalize(camera[0].xyz)), dot(way, normalize(camera[1].xyz)),
                      1 - dot(way, normalize(camera[3].xyz)));
        let uv = r.xy / max(2 * length(r), 1e-6);
        let mirror = textureSampleLevel(baked, edge, vec2f(0.5 + uv.x, 0.5 - uv.y), 0).rgb;
        color = vec4f(mix(color.rgb, mirror, shine), color.a);
    }
    let start = (*view).fog.w;
    let far = saturate((length(in.delta) - start) / max((*view).sun.w - start, 1));
    if (mode & FOG) != 0 { color = vec4f(mix(color.rgb, (*view).fog.rgb, far), color.a); }
    if (mode & FADES) != 0 { color *= 1 - far; }
    if draws[in.number].blend == 0 {
        // The first layer of a blend replaces what was there.
        if (mode & WEIGHTED) != 0 { color = vec4f(color.rgb * color.a, color.a); }
        // Browsers show the page through anything else.
        color.a = 1;
    }
    return color;
}

#include <metal_stdlib>
using namespace metal;

struct Vertex {
    packed_float3 position, normal;
    packed_float2 uv, light;
    packed_uchar4 color;
};
struct Draw {
    uint buffer, first, count, texture, light, mode, blend, view;
    float4 color;
    float4 place[3];
    float4 clip;
};
struct View {
    float4x4 camera;
    float4 eye, fog, sun, sunColor, ambient, area;
    // Place and reach, then colour. The last part of eye says how many.
    struct { float4 place, color; } lights[16];
};
// These match src/engine/draw.rs. Nothing discards pixels: having
// that in the shader cost a third of the time, even where it wasn't used.
constant uint SCREEN = 1, LIT = 2, FOG = 4, WEIGHTED = 16, FADES = 32, BAKED = 64, CLAMPED = 2048, REFLECTS = 4096;

struct Point {
    float4 position [[position]];
    float2 uv, light;
    float4 color;
    float3 normal, delta;
};

vertex Point sceneVertex(uint id [[vertex_id]], const device Vertex *mesh [[buffer(0)]],
                         constant View &view [[buffer(1)]], constant Draw &draw [[buffer(2)]]) {
    Vertex v = mesh[id];
    Point out;
    out.uv = v.uv;
    out.light = v.light;
    out.color = float4(uchar4(v.color)) / 255 * draw.color;
    float4 p = float4(float3(v.position), 1);
    float4 n = float4(float3(v.normal), 0);
    if (draw.mode & SCREEN) {
        out.position = float4(p.x / view.area.z * 2 - 1, 1 - p.y / view.area.w * 2, 0, 1);
        out.normal = out.delta = 0;
        return out;
    }
    float3 world = float3(dot(draw.place[0], p), dot(draw.place[1], p), dot(draw.place[2], p));
    out.normal = float3(dot(draw.place[0], n), dot(draw.place[1], n), dot(draw.place[2], n));
    out.delta = world - view.eye.xyz;
    out.position = view.camera * float4(world, 1);
    return out;
}

// What shots and the like add to the light of the sun.
static float3 lamps(constant View &view, float3 delta, float3 normal) {
    float3 sum = 0;
    for (int i = 0; i < int(view.eye.w); i++) {
        float3 way = view.lights[i].place.xyz - view.eye.xyz - delta;
        float far = length(way);
        // Surfaces that face it nearly sideways still get most of it.
        float faces = saturate(dot(normal, way) / max(far, 0.01) * 4);
        sum += view.lights[i].color.rgb * faces * saturate(1 - far / view.lights[i].place.w);
    }
    return sum;
}

fragment float4 sceneFragment(Point in [[stage_in]], constant View &view [[buffer(1)]],
                              constant Draw &draw [[buffer(2)]],
                              texture2d<float> picture [[texture(0)]],
                              texture2d<float> baked [[texture(1)]],
                              sampler tiled [[sampler(0)]], sampler edge [[sampler(1)]]) {
    float4 texel = draw.mode & CLAMPED ? picture.sample(edge, in.uv) : picture.sample(tiled, in.uv);
    float shine = texel.a;
    if (draw.mode & WEIGHTED) texel.a = 1;
    float4 color = texel * in.color;
    float length2 = dot(in.normal, in.normal);
    float sun = length2 > 0 ? saturate(-dot(in.normal, view.sun.xyz) / sqrt(length2)) : 0;
    float3 side = cross(dfdx(in.delta), dfdy(in.delta));
    float3 more = 0;
    if (draw.mode & (BAKED | LIT)) {
        // Buildings have no normals of their own.
        float3 normal = length2 > 0 ? in.normal : side * (dot(side, in.delta) > 0 ? -1 : 1);
        more = lamps(view, in.delta, normal / max(length(normal), 1e-9));
    }
    if (draw.mode & BAKED)
        color.rgb *= saturate(more + baked.sample(edge, in.light).rgb +
                              (length2 > 0 ? view.ambient.rgb + sun * view.sunColor.rgb : 0));
    else if (draw.mode & LIT)
        color.rgb *= saturate(more + view.ambient.rgb + sun * view.sunColor.rgb);
    if (draw.mode & REFLECTS) {
        // The picture is what a mirror ball would show from here.
        float3 axes[3] = {normalize(float3(view.camera[0][0], view.camera[1][0], view.camera[2][0])),
                          normalize(float3(view.camera[0][1], view.camera[1][1], view.camera[2][1])),
                          normalize(float3(view.camera[0][3], view.camera[1][3], view.camera[2][3]))};
        float3 way = reflect(normalize(in.delta), in.normal / max(sqrt(length2), 1e-9));
        float3 r = float3(dot(way, axes[0]), dot(way, axes[1]), 1 - dot(way, axes[2]));
        float2 uv = r.xy / max(2 * length(r), 1e-6);
        color.rgb = mix(color.rgb, baked.sample(edge, float2(0.5 + uv.x, 0.5 - uv.y)).rgb, shine);
    }
    float far = saturate((length(in.delta) - view.fog.w) / max(view.sun.w - view.fog.w, 1.0));
    if (draw.mode & FOG) color.rgb = mix(color.rgb, view.fog.rgb, far);
    if (draw.mode & FADES) color *= 1 - far;
    // The first layer of a blend replaces what was there.
    if ((draw.mode & WEIGHTED) && draw.blend == 0) color.rgb *= color.a;
    return color;
}

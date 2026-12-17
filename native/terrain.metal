#include <metal_stdlib>
using namespace metal;

struct Frame {
    float4 originSpacing;
    float4 eyeAspect;
    float4 right;
    float4 up;
    float4 forward;
    float4 fog, direction, sun, ambient, cloudHeight, cloudSpeed, wind, water, extent, tile;
    float4 options; // elapsed seconds, overview, reflection pass, equipped weapon
};

float3 fogColor(constant Frame &f) {
    return pow(f.fog.rgb, float3(2.2));
}

float3 haze(float3 rgb, float distanceToEye, constant Frame &f) {
    float2 range = f.options.y > 0.5 ? float2(1400, 3500) : float2(f.fog.w, f.direction.w);
    return mix(rgb, fogColor(f), smoothstep(range.x, range.y, distanceToEye));
}

float3 lighting(float3 n, constant Frame &f) {
    return f.ambient.rgb + f.sun.rgb * saturate(dot(n, -normalize(f.direction.xyz)));
}

struct Vertex {
    float4 position [[position]];
    float4 weights;
    float2 uv;
    float3 normal;
    float3 delta;
};

float4 projectWorld(float3 d, constant Frame &f) {
    float z = dot(d,f.forward.xyz);
    return float4(dot(d,f.right.xyz)*1.45/f.eyeAspect.w,
                         dot(d,f.up.xyz)*1.45, (z-0.15)*4000.0/3999.85, z);
}

float heightAt(device const float *h, uint2 p) {
    return h[(p.x & 255u) + 256u * (p.y & 255u)];
}

vertex Vertex terrainVertex(uint id [[vertex_id]], device const float *h [[buffer(0)]],
                            constant Frame &f [[buffer(1)]], device const uchar4 *layers [[buffer(2)]],
                            device const uchar *holes [[buffer(3)]]) {
    const uint2 corners[] = {uint2(0,0), uint2(1,0), uint2(0,1),
                             uint2(1,0), uint2(1,1), uint2(0,1)};
    uint2 p = uint2((id / 6) % 256, id / 1536) + corners[id % 6];
    float stepSize = f.originSpacing.w;
    float3 world = f.originSpacing.xyz + float3(float2(p) * stepSize, heightAt(h,p));
    float3 n = float3(heightAt(h,p-uint2(1,0))-heightAt(h,p+uint2(1,0)),
                      heightAt(h,p-uint2(0,1))-heightAt(h,p+uint2(0,1)), 2*stepSize);
    float3 d = world - f.eyeAspect.xyz;
    float4 clip = projectWorld(d, f);
    if (holes[id / 6]) clip = float4(0,0,-1,1);
    float4 weights = float4(layers[(p.x & 255u) + 256u * (p.y & 255u)]);
    return {clip, weights / max(dot(weights, float4(1.0)), 1.0), float2(p), normalize(n), d};
}

fragment float4 terrainFragment(Vertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]],
                                 constant Frame &f [[buffer(1)]]) {
    if (f.options.z > 0.5 && v.delta.z + f.eyeAspect.z < f.water.z) discard_fragment();
    constexpr sampler tiled(coord::normalized, address::repeat, filter::linear, mip_filter::linear);
    // Provisional tiling in grid cells. The fifth slice is the mission detail map.
    float3 surface = float3(0.0);
    for (uint i = 0; i < 4; ++i) {
        surface += v.weights[i] * tiles.sample(tiled, v.uv / 8.0, i).rgb;
    }
    float detail = tiles.sample(tiled, v.uv, 4u).r;
    float contrast = 1.0 - smoothstep(30.0, 180.0, length(v.delta));
    surface *= 1.0 + contrast * clamp(sqrt(detail) - 0.5, -0.35, 0.35);
    float3 n = normalize(v.normal);
    return float4(haze(lighting(n, f) * surface, length(v.delta), f), 1);
}

struct BuildingVertex {
    float4 position [[position]];
    float2 uv;
    float3 light;
    float3 delta;
    uint layer [[flat]];
    float cutout [[flat]];
};

vertex BuildingVertex buildingVertex(uint id [[vertex_id]],
                                    device const float4 *mesh [[buffer(0)]],
                                    constant Frame &f [[buffer(1)]]) {
    float4 point = mesh[3*id];
    float4 material = mesh[3*id+1];
    float3 d = point.xyz - f.eyeAspect.xyz;
    return {projectWorld(d, f), material.xy, lighting(mesh[3*id+2].xyz, f), d, uint(point.w), material.w};
}

fragment float4 buildingFragment(BuildingVertex v [[stage_in]],
                                 texture2d_array<float> tiles [[texture(0)]],
                                 constant Frame &f [[buffer(1)]]) {
    if (f.options.z > 0.5 && v.delta.z + f.eyeAspect.z < f.water.z) discard_fragment();
    constexpr sampler tiled(coord::normalized, address::repeat, filter::linear, mip_filter::linear);
    float4 texel = tiles.sample(tiled, v.uv, v.layer);
    if (v.cutout > 0.5 && texel.a < 0.4) discard_fragment();
    float3 color = texel.rgb * v.light;
    return float4(haze(color, length(v.delta), f), 1);
}

struct SkyVertex {
    float4 position [[position]];
    float3 ray;
};

vertex SkyVertex skyVertex(uint id [[vertex_id]], constant Frame &f [[buffer(1)]]) {
    float2 xy = float2(id == 1 ? 3.0 : -1.0, id == 2 ? 3.0 : -1.0);
    float3 ray = f.forward.xyz + (xy.x*f.eyeAspect.w*f.right.xyz + xy.y*f.up.xyz)/1.45;
    return {float4(xy, 0.999999, 1.0), ray};
}

// The DML faces run front, right, back, left, up, down. Both missions
// disable the bottom texture. The top's bottom edge joins the front.
fragment float4 skyFragment(SkyVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
                            texture2d_array<float> sky [[texture(1)]]) {
    constexpr sampler faceSampler(coord::normalized,address::clamp_to_edge,filter::linear);
    constexpr sampler repeatSampler(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    float3 d = normalize(v.ray);
    if (d.z <= 0.0) return float4(fogColor(f),1);
    float3 a = abs(d);
    uint face;
    float2 uv;
    if (a.z >= max(a.x,a.y)) {
        face = 4;
        uv = d.xy/a.z;
    } else if (a.y >= a.x) {
        face = d.y > 0.0 ? 0u : 2u;
        uv = float2(d.x*sign(d.y), -d.z)/a.y;
    } else {
        face = d.x > 0.0 ? 1u : 3u;
        uv = float2(-d.y*sign(d.x), -d.z)/a.x;
    }
    float3 color = sky.sample(faceSampler, uv*0.5+0.5, face, level(0.0)).rgb;
    for (uint i=0; i<uint(f.wind.w); i++) {
        float2 drift = f.wind.xy * (f.options.x * 32.0 * f.cloudSpeed[i]);
        float2 coord = 0.5 + d.xy * f.cloudHeight[i] / (d.z+0.12) - drift;
        float4 cloud = sky.sample(repeatSampler,coord,7u+i);
        // ImageIO premultiplies before sRGB texture decoding.
        float3 tint = cloud.rgb / pow(max(cloud.a,0.02),2.2);
        color = mix(color,saturate(tint),cloud.a*smoothstep(0.02,0.22,d.z));
    }
    return float4(mix(fogColor(f),color,smoothstep(0.0,0.13,d.z)),1);
}

struct WaterVertex {
    float4 position [[position]];
    float3 delta;
    float4 projected;
};

vertex WaterVertex waterVertex(uint id [[vertex_id]], constant Frame &f [[buffer(1)]]) {
    const float2 corners[] = {float2(0,0),float2(1,0),float2(0,1),
                              float2(1,0),float2(1,1),float2(0,1)};
    float3 d = f.water.xyz + float3(corners[id]*f.extent.xy,0) - f.eyeAspect.xyz;
    float4 clip = projectWorld(d,f);
    return {clip,d,clip};
}

fragment float4 waterFragment(WaterVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
                              texture2d_array<float> sky [[texture(1)]],
                              texture2d<float> reflected [[texture(2)]]) {
    constexpr sampler tiled(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    constexpr sampler edge(coord::normalized,address::clamp_to_edge,filter::linear);
    float2 uv = (v.delta.xy+f.eyeAspect.xy-f.water.xy)/f.tile.xy;
    uint waterLayer = 7u + uint(f.wind.w);
    float3 base = sky.sample(tiled,uv + f.options.x*float2(0.012,-0.006),waterLayer).rgb;
    float3 ripple = sky.sample(tiled,uv.yx - f.options.x*float2(0.009,0.015),waterLayer).rgb;
    float2 screen = 0.5 + float2(0.5,-0.5)*v.projected.xy/v.projected.w;
    float2 offset = (base.rg-ripple.gr)*0.025;
    float3 mirror = reflected.sample(edge,screen+offset).rgb;
    float3 ray = normalize(v.delta);
    float3 env = sky.sample(tiled,0.5 + ray.xy*0.45 + offset,6u).rgb;
    float fresnel = pow(saturate(1.0-abs(ray.z)),5.0);
    float amount = saturate(f.extent.z + 0.65*fresnel);
    float3 surface = mix((base+ripple)*0.5,mix(mirror,env,0.15),amount);
    return float4(haze(surface,length(v.delta),f),mix(f.water.w,1.0,fresnel));
}

// View-space weapon geometry uses a small near-depth interval so walls
// cannot slice through the launcher. The source model points along +Y.
struct WeaponVertex {
    float4 position [[position]];
    float2 uv;
    float light;
    uint layer [[flat]];
};

// Look along the rails from slightly above and to the left of the stock.
float3 launcherRotate(float3 v) {
    const float pitch = 0.16, yaw = 0.09;
    v.yz = cos(pitch)*v.yz + sin(pitch)*float2(-v.z,v.y);
    v.xy = cos(yaw)*v.xy + sin(yaw)*float2(v.y,-v.x);
    return v;
}

float launcherRecoil(float remaining, float weapon) {
    if (weapon==1.0) return 0.24*saturate((remaining-0.08)/0.07);
    if (weapon==2.0) return saturate((remaining-0.64)/0.26);
    return saturate((remaining - 1.48)/0.27);
}

// Motion contains cooldown, ground speed and equip amount for both draws.
float4 launcherProject(float3 point, float3 motion, constant Frame &f) {
    float recoil = launcherRecoil(motion.x,f.options.w);
    float reload = f.options.w==1.0 ? 0.0 : sin(3.14159265*saturate(motion.x/0.5));
    float bob = 0.009*sin(f.options.x*13.0)*saturate(motion.y/12.0);
    float3 p = launcherRotate(point) + float3(0.155,0.90-recoil*0.10,
                                              -0.31+bob+0.038*recoil-0.10*reload-0.40*motion.z);
    // Leave room above the longer barrels for the reticle.
    if (f.options.w==1.0) p += float3(0.075,0.04,-0.045);
    if (f.options.w==2.0) p += float3(0.09,0.08,-0.165);
    return float4(p.x*1.55/f.eyeAspect.w, p.z*1.55, 0.04*(p.y-0.1), p.y);
}

vertex WeaponVertex launcherVertex(uint id [[vertex_id]], device const float4 *mesh [[buffer(0)]],
                                     constant Frame &f [[buffer(1)]], constant float4 &gun [[buffer(2)]],
                                     constant float &angleBarrel [[buffer(3)]]) {
    float4 point = mesh[3*id];
    float4 material = mesh[3*id+1];
    float3 n = mesh[3*id+2].xyz;
    float3 p = point.xyz;
    float remaining = gun.x;
    uint layer = uint(point.w);
    if (layer == 1u) {
        uint phase = uint(f.options.x*30.0) % 26u;
        layer += phase > 20u ? phase-20u : 0u;
    }
    if (f.options.w==1.0 && material.z>=5.0 && material.z<=9.0) {
        float2 pivot=float2(-0.009,-0.0027);
        float c=cos(angleBarrel), s=sin(angleBarrel);
        float2x2 turn=float2x2(float2(c,s),float2(-s,c));
        p.xz=pivot+turn*(p.xz-pivot);
        n.xz=turn*n.xz;
    }
    if (f.options.w==0.0 && material.z == 7.0) {
        float2 pivot = float2(-0.0014,0.0358);
        float angle = f.options.x*18.85;
        float2x2 turn = float2x2(float2(cos(angle),sin(angle)),float2(-sin(angle),cos(angle)));
        p.xy = pivot + turn*(p.xy-pivot);
        n.xy = turn*n.xy;
        if (remaining>0.25 || gun.y<0.5) p.y = -3.0;
        else p.z -= 0.22*saturate(remaining/0.25);
    }
    float4 clip = launcherProject(p,gun.xzw,f);
    n = launcherRotate(n);
    float light = 0.56+0.6*saturate(dot(n,normalize(float3(-0.4,-0.55,0.8))))+0.35*launcherRecoil(remaining,f.options.w);
    return {clip,material.xy,light,layer};
}

fragment float4 launcherFragment(WeaponVertex v [[stage_in]],texture2d_array<float> images [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    return float4(images.sample(s,v.uv,v.layer).rgb*v.light,1);
}

struct EffectVertex {
    float4 position [[position]];
    float2 uv;
    float intensity;
    uint layer [[flat]];
    uint kind [[flat]];
};

struct Effect {
    float4 positionLife;
    float4 velocityKind;
};

vertex EffectVertex effectVertex(uint id [[vertex_id]], uint instance [[instance_id]],
                                 constant Frame &f [[buffer(1)]], constant Effect *effects [[buffer(2)]]) {
    const float2 corners[] = {float2(-1,-1),float2(1,-1),float2(-1,1),
                              float2(1,-1),float2(1,1),float2(-1,1)};
    float2 p = corners[id];
    float4 effect = effects[instance].positionLife;
    float4 motion = effects[instance].velocityKind;
    uint kind = uint(motion.w);
    float2 uv = 0.5+p*float2(0.5,-0.5);
    float2 scale = float2(1.0/f.eyeAspect.w,1.0);
    if (kind==3u) {
        float3 tip = f.options.w==0.0 ? float3(0.0,0.575138,0.014808) :
                     f.options.w==1.0 ? float3(-0.009,0.695,0.0) : float3(0,0.912,0.049);
        float4 muzzle = launcherProject(tip,effect.xyz,f);
        float2 size = f.options.w==0.0 ? float2(0.19,0.11) : float2(0.105);
        float4 clip = float4(muzzle.xy/muzzle.w + p*size*scale,0.001,1.0);
        return {clip,uv,effect.w*1.7,36u,uint(f.options.w)};
    }
    float3 d = effect.xyz-f.eyeAspect.xyz;
    bool blast = effect.w<0.0;
    float progress = saturate(1.0+effect.w/0.56);
    float4 clip = projectWorld(d,f);
    float size = blast ? 1.5+4.0*smoothstep(0.0,0.5,progress) : 0.43;
    float intensity = blast ? 1.6*(1.0-smoothstep(0.65,1.0,progress)) : smoothstep(1.2,4.0,clip.w);
    uint layer = blast ? 7u+min(27u,uint(progress*28.0)) : 35u;
    if (kind==1u && !blast) {
        // Project the swept tracer, widening end-on shots to a visible dot.
        float3 v=motion.xyz;
        float3 tail=d-v*min(3.0-effect.w,15.0/max(length(v),0.001));
        float4 back=projectWorld(tail,f);
        float2 axis=(clip.xy/max(clip.w,0.15)-back.xy/max(back.w,0.15))/scale;
        float2 along=length(axis)>0.0001 ? normalize(axis) : float2(0,1);
        if (p.y<0) clip=back;
        clip.xy+=(along*p.y+float2(-along.y,along.x)*p.x)*scale*max(0.0725,0.002*clip.w);
        return {clip,uv,intensity,35u,kind};
    }
    if (kind==1u) { size=0.35; intensity=-effect.w*12.0; }
    if (kind==2u && !blast) size=max(0.21,0.003*clip.w);
    clip.xy += p*scale*1.45*size;
    clip.z -= 0.00005*clip.w;
    return {clip,uv,intensity,layer,kind};
}

fragment float4 effectFragment(EffectVertex v [[stage_in]], texture2d_array<float> images [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float2 q=v.uv-0.5;
    float3 color=images.sample(s,v.uv,v.layer).rgb;
    if (v.kind!=0u) {
        float3 tint=v.kind==1u ? float3(1.0,0.95,0.36) : float3(1.0,0.42,0.07);
        float glow=exp(-dot(q,q)*22.0);
        if (v.layer==35u && v.kind==1u) glow=exp(-q.x*q.x*24.0)*smoothstep(0.0,0.9,1.0-v.uv.y);
        color=tint*(v.layer==35u ? glow*1.8 : max(color.r,max(color.g,color.b))+glow*0.4);
    } else if (v.layer==35u) {
        q*=float2(2,5);
        color=(color+float3(0.12,0.45,1.0))*exp(-dot(q,q)*3.0);
    }
    return float4(color*v.intensity,0);
}

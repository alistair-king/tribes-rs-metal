#include <metal_stdlib>
using namespace metal;

struct Frame {
    float4 originSpacing;
    float4 eyeAspect;
    float4 right;
    float4 up;
    float4 forward;
    float4 fog, direction, sun, ambient, cloudHeight, cloudSpeed, wind, water, extent, tile, oceanFog;
    float4 options; // elapsed seconds, overview, reflection pass, equipped weapon
};

float3 fogColor(constant Frame &f) {
    return pow(f.fog.rgb, float3(2.2));
}

float3 haze(float3 rgb, float distanceToEye, constant Frame &f) {
    float2 range = f.options.y > 0.5 ? float2(1400, 3500) : float2(f.fog.w, f.direction.w);
    return mix(rgb, fogColor(f), smoothstep(range.x, range.y, distanceToEye));
}

// Archipelago has a fog volume ending at sea level. Only the underwater
// part of the sight line contributes. Mirrored cameras stay in clear air.
float3 oceanHaze(float3 rgb, float3 delta, constant Frame &f) {
    if (f.oceanFog.w<=0.0 || f.options.z>0.5) return rgb;
    float start=f.eyeAspect.z-f.water.z, end=start+delta.z;
    float depth=-min(start,end);
    if (depth<=0.0) return rgb;
    float submerged=length(delta)*saturate(depth/max(abs(delta.z),0.0001));
    return mix(rgb,pow(f.oceanFog.rgb,float3(2.2)),1.0-exp(-submerged/f.oceanFog.w));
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
    return float4(haze(oceanHaze(lighting(n, f) * surface, v.delta, f), length(v.delta), f), 1);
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
    return float4(haze(oceanHaze(color, v.delta, f), length(v.delta), f), 1);
}

bool inWater(float3 world, constant Frame &f) {
    return f.water.w>0 && world.z<f.water.z &&
        all(world.xy>=f.water.xy) && all(world.xy<=f.water.xy+f.extent.xy);
}

vertex BuildingVertex casingVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        device const float4 *mesh [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant float4 *poses [[buffer(2)]]) {
    float4 center=poses[3*instance];
    float3 x=poses[3*instance+1].xyz, y=poses[3*instance+2].xyz;
    float3x3 rotation=float3x3(x,y,cross(x,y));
    float3 d=center.xyz-f.eyeAspect.xyz+rotation*mesh[3*id].xyz;
    float3 normal=rotation*mesh[3*id+2].xyz;
    return {projectWorld(d,f),mesh[3*id+1].xy,lighting(normal,f),d,0u,center.w};
}

fragment float4 casingFragment(BuildingVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
        constant uint &wet [[buffer(2)]], texture2d_array<float> tiles [[texture(0)]]) {
    if (inWater(v.delta+f.eyeAspect.xyz,f)!=(wet!=0)) discard_fragment();
    constexpr sampler s(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    float3 rgb=tiles.sample(s,v.uv,0u).rgb*v.light;
    return float4(haze(oceanHaze(rgb,v.delta,f),length(v.delta),f),v.cutout);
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

// DML faces run front, right, back, left, up, down. The top's bottom edge joins the front.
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
    return float4(oceanHaze(haze(surface,length(v.delta),f),v.delta,f),mix(f.water.w,1.0,fresnel));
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
float3 launcherRotate(float3 v, float weapon) {
    const float pitch = 0.16;
    float yaw = weapon==3.0 ? -0.18 : 0.09;
    v.yz = cos(pitch)*v.yz + sin(pitch)*float2(-v.z,v.y);
    v.xy = cos(yaw)*v.xy + sin(yaw)*float2(v.y,-v.x);
    return v;
}

float launcherRecoil(float remaining, float weapon) {
    if (weapon==1.0) return 0.24*saturate((remaining-0.08)/0.07);
    if (weapon==3.0) return remaining>0.0 ? 1.0-smoothstep(0.0,0.5,remaining) : 0.0;
    if (weapon==2.0) return saturate((remaining-0.64)/0.26);
    return saturate((remaining - 1.48)/0.27);
}

// The mortar supplies two normalized script phases in place of cooldown and ammo.
float4 launcherProject(float3 point, float3 motion, float reloadPhase, constant Frame &f) {
    float recoil = launcherRecoil(motion.x,f.options.w);
    float reload = f.options.w!=0.0 ? 0.0 : sin(3.14159265*saturate(motion.x/0.5));
    if (f.options.w==3.0) reload=sin(3.14159265*saturate(reloadPhase));
    float bob = 0.009*sin(f.options.x*13.0)*saturate(motion.y/12.0);
    float3 p = launcherRotate(point,f.options.w) + float3(0.155,0.90-recoil*0.10,
                                              -0.31+bob+0.038*recoil-0.10*reload-0.40*motion.z);
    // Leave room above the longer barrels for the reticle.
    if (f.options.w==1.0) p += float3(0.075,0.04,-0.045);
    if (f.options.w==3.0) p += float3(0.24,-0.17,-0.14);
    if (f.options.w==2.0) p += float3(0.09,0.08,-0.165);
    return float4(p.x*1.55/f.eyeAspect.w, p.z*1.55, 0.04*(p.y-0.1), p.y);
}

float3 boneRotate(float4 q, float3 p) {
    float3 a = cross(q.xyz,p);
    return p + 2.0*(cross(q.xyz,a)-q.w*a);
}

// Apply the authored loader deformation before the rigid joint transform.
// Each vertex addresses its own rest frame followed by the reload keys.
void animateLauncher(thread float3 &p, thread float3 &n, uint group, uint base,
                     constant float4 *pose, device const float4 *loader) {
    if (group==0u) return;
    float4 rotation=pose[2*(group-1)];
    float4 offset=pose[2*(group-1)+1];
    if (group==3u && offset.w>0.0) {
        uint a=2*(base+uint(floor(offset.w)));
        uint b=2*(base+uint(ceil(offset.w)));
        p+=mix(loader[a].xyz,loader[b].xyz,fract(offset.w));
        n+=mix(loader[a+1].xyz,loader[b+1].xyz,fract(offset.w));
    }
    p=boneRotate(rotation,p)+offset.xyz;
    n=boneRotate(rotation,n);
}

vertex WeaponVertex launcherVertex(uint id [[vertex_id]], device const float4 *mesh [[buffer(0)]],
                                     constant Frame &f [[buffer(1)]], constant float4 &gun [[buffer(2)]],
                                     constant float4 *pose [[buffer(4)]],
                                     device const float4 *loader [[buffer(5)]]) {
    float4 point = mesh[3*id];
    float4 material = mesh[3*id+1];
    float3 n = mesh[3*id+2].xyz;
    float3 p = point.xyz;
    // Mortar joint keys follow the grenade loader in the animation buffer.
    if (f.options.w==3.0 && gun.x>0.0) {
        float frame=saturate(gun.x)*33.0;
        uint a=2*(uint(mesh[3*id+2].w)+min(32u,uint(frame)));
        float t=frame-min(32.0,floor(frame));
        float4 qa=loader[a], qb=loader[a+2];
        if (dot(qa,qb)<0.0) qb=-qb;
        float4 q=normalize(mix(qa,qb,t));
        p=boneRotate(q,p)+mix(loader[a+1].xyz,loader[a+3].xyz,t);
        n=boneRotate(q,n);
    } else {
        animateLauncher(p,n,uint(material.w),uint(mesh[3*id+2].w),pose,loader);
    }
    float remaining = gun.x;
    uint layer = uint(point.w);
    // The first joint's spare component marks hidden disc geometry.
    // The second holds the frame offset from the case image file list.
    if (layer == 1u) layer += uint(pose[3].w);
    float4 clip = launcherProject(p,gun.xzw,gun.y,f);
    if (material.w==1.0 && pose[1].w<0.0) clip=float4(0,0,2,1);
    n = launcherRotate(n,f.options.w);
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

struct Tracer {
    float4 color;
    float length, width, minPixels, crossSize, crossCos;
    uint renderCross, alpha;
    float viewportHeight;
};
struct TracerVertex {
    float4 position [[position]];
    float2 uv;
    float3 world;
    float4 tint;
    uint layer [[flat]];
};

vertex TracerVertex tracerVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        constant Frame &f [[buffer(1)]], constant float4 *segments [[buffer(2)]],
        constant Tracer &t [[buffer(3)]]) {
    const float2 corners[]={float2(-1,-1),float2(1,-1),float2(-1,1),
                            float2(1,-1),float2(1,1),float2(-1,1)};
    float2 p=corners[id%6];
    bool endOn=id>=6;
    float4 tip=segments[instance*2];
    float3 head=tip.xyz-f.eyeAspect.xyz;
    float3 tail=segments[instance*2+1].xyz-f.eyeAspect.xyz;
    float3 path=head-tail;
    float span=length(path);
    float front=dot(head,f.forward.xyz), back=dot(tail,f.forward.xyz);
    TracerVertex hidden={float4(0,0,-1,1),float2(0),float3(0),float4(0),0u};
    if (span<0.00001 || max(front,back)<=0.15) return hidden;
    float alignment=abs(dot(path/span,head/max(length(head),0.001)));
    if (endOn && (t.renderCross==0 || alignment<t.crossCos || front<=0.15)) return hidden;
    // Clip the centre line before perspective division. Keep the texture's
    // original longitudinal coordinates when an endpoint passes the camera.
    float u0=back<0.15 ? (0.15-back)/(front-back) : 0.0;
    float u1=front<0.15 ? (0.15-back)/(front-back) : 1.0;
    float4 a=projectWorld(tail+path*u0,f), b=projectWorld(tail+path*u1,f);
    float2 aspect=float2(f.eyeAspect.w,1);
    float2 line=(b.xy/b.w-a.xy/a.w)*aspect;
    float u=endOn || p.x>0 ? u1 : u0;
    float3 d=tail+path*u;
    float4 clip=projectWorld(d,f);
    float2 offset=p;
    if (!endOn) {
        if (length(line)<0.00001) return hidden;
        offset=normalize(float2(-line.y,line.x))*p.y;
    }
    float radius=max(0.725*(endOn?t.crossSize:t.width),t.minPixels*clip.w/max(t.viewportHeight,1.0));
    clip.xy+=offset*radius/aspect;
    float2 uv=float2(endOn ? 0.5+0.5*p.x : u,0.5-0.5*p.y);
    float opacity=t.color.a*tip.w*smoothstep(0.15,1.0,clip.w);
    return {clip,uv,d+f.eyeAspect.xyz,float4(t.color.rgb,opacity),uint(endOn)};
}

fragment float4 tracerFragment(TracerVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
        constant uint &wet [[buffer(2)]], texture2d_array<float> images [[texture(0)]]) {
    // A single tracer can span both passes when the bullet enters water.
    if (inWater(v.world,f)!=(wet!=0)) discard_fragment();
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float4 texel=images.sample(s,v.uv,v.layer);
    float alpha=v.tint.a*texel.a;
    return float4(texel.rgb*v.tint.rgb*alpha,alpha);
}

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
    if (kind==5u) {
        float3 tip = f.options.w==0.0 ? float3(0.0,0.575138,0.014808) :
                     f.options.w==1.0 ? float3(-0.009,0.695,0.0) : float3(0,0.912,0.049);
        float4 muzzle = launcherProject(tip,effect.xyz,0.0,f);
        float2 size = f.options.w==0.0 ? float2(0.19,0.11) : float2(0.105);
        float4 clip = float4(muzzle.xy/muzzle.w + p*size*scale,0.001,1.0);
        return {clip,uv,effect.w*1.7,36u,uint(f.options.w)};
    }
    float3 d = effect.xyz-f.eyeAspect.xyz;
    if (kind==4u) {
        // World-space muzzle, separate from the first-person overlay.
        uint weapon=uint(motion.x);
        float4 clip=projectWorld(d,f);
        float2 size=weapon==0u ? float2(0.65,0.38) : float2(0.44);
        float c=cos(motion.y), s=sin(motion.y);
        clip.xy+=float2x2(c,s,-s,c)*(p*size)*scale*1.45;
        return {clip,uv,effect.w*2.2,weapon==1u ? 40u : 36u,weapon};
    }
    bool blast = effect.w<0.0;
    float progress = blast ? saturate(1.0+effect.w/motion.x) : 0.0;
    float4 clip = projectWorld(d,f);
    float size = blast ? 1.5+4.0*smoothstep(0.0,0.5,progress) : 0.43;
    float intensity = blast ? 1.6*(1.0-smoothstep(0.65,1.0,progress)) : smoothstep(1.2,4.0,clip.w);
    uint layer = blast ? 7u+min(27u,uint(progress*28.0)) : 35u;
    if (kind==3u && blast) {
        if (motion.y<0.5) layer=41u+min(27u,uint(progress*28.0));
        size*=2.0;
    }
    clip.xy += p*scale*1.45*size;
    clip.z -= 0.00005*clip.w;
    return {clip,uv,intensity,layer,kind};
}

fragment float4 effectFragment(EffectVertex v [[stage_in]], texture2d_array<float> images [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float2 q=v.uv-0.5;
    float3 color=images.sample(s,v.uv,v.layer).rgb;
    if (v.kind!=0u && v.kind!=3u) {
        float3 tint=v.kind==1u ? float3(1.0,0.95,0.36) : float3(1.0,0.42,0.07);
        float glow=exp(-dot(q,q)*22.0);
        color=tint*(v.layer==35u ? glow*1.8 : max(color.r,max(color.g,color.b))+glow*0.4);
    } else if (v.layer==35u) {
        q*=float2(2,5);
        color=(color+float3(0.12,0.45,1.0))*exp(-dot(q,q)*3.0);
    }
    return float4(color*v.intensity,0);
}

// Training boxes use the same half extents as the swept projectile test.
struct PracticeBox { float4 centerHealth, halfSizeClass, flash; };
struct PracticeVertex {
    float4 position [[position]];
    float2 uv;
    float3 delta;
    float4 info;
    float shade;
};
vertex PracticeVertex practiceVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        constant Frame &f [[buffer(1)]], constant PracticeBox *boxes [[buffer(2)]]) {
    const float2 corners[] = {float2(-1,-1),float2(1,-1),float2(-1,1),
                              float2(-1,1),float2(1,-1),float2(1,1)};
    float2 uv=corners[id%6];
    uint face=id/6;
    float signFace=(face%2==0) ? 1.0 : -1.0;
    float3 local=face<2 ? float3(signFace,uv.x*signFace,uv.y) :
                 face<4 ? float3(-uv.x*signFace,signFace,uv.y) : float3(uv.x,uv.y*signFace,signFace);
    PracticeBox box=boxes[instance];
    float3 d=box.centerHealth.xyz+local*box.halfSizeClass.xyz-f.eyeAspect.xyz;
    float aspect=face<4 ? box.halfSizeClass.z/box.halfSizeClass.x : 1.0;
    return {projectWorld(d,f),uv,d,float4(box.centerHealth.w,box.halfSizeClass.w,box.flash.x,aspect),
            face<2 ? 0.74 : face<4 ? 0.95 : 1.0};
}

fragment float4 practiceFragment(PracticeVertex v [[stage_in]], constant Frame &f [[buffer(1)]]) {
    if (f.options.z>0.5 && v.delta.z+f.eyeAspect.z<f.water.z) discard_fragment();
    float2 q=v.uv;
    float3 accent=v.info.y<0.5 ? float3(0.02,0.85,1.0) :
                  v.info.y<1.5 ? float3(1.0,0.52,0.02) : float3(1.0,0.09,0.16);
    float3 steel=float3(0.035,0.052,0.075);
    float3 rgb=steel;
    float r=length(q*float2(1.0,v.info.w));
    float aa=clamp(fwidth(r),0.001,0.12);
    float rings=1.0-smoothstep(0.055,0.055+aa,min(abs(r-0.72),abs(r-0.43)));
    rgb=mix(rgb,accent,max(rings,1.0-smoothstep(0.20,0.20+aa,r)));
    if (abs(q.x)>0.91 || abs(q.y)>0.95) rgb=accent*0.65;
    if (q.y>0.65 && q.y<0.84 && abs(q.x)<0.81)
        rgb=(q.x+0.81)<1.62*v.info.x ? float3(0.48,1.0,0.15) : float3(0.19,0.025,0.02);
    if (abs(q.y+0.74)<0.085 && abs(q.x)<0.32*(1.0+v.info.y) &&
        fract((q.x+q.y*0.3)*5.0)<0.55) rgb=accent;
    rgb=mix(rgb*v.shade,float3(1.0),v.info.z*0.85);
    return float4(haze(rgb,length(v.delta),f),1.0);
}

struct ArmourPart { float4 positionBone, normal, uv; };
struct ArmourBone { float4 rotation, offset; };
struct ArmourVertex {
    float4 position [[position]];
    float3 delta;
    float3 normal;
    float2 uv;
    float4 status;
};

vertex ArmourVertex armourVertex(uint id [[vertex_id]],
        device const ArmourPart *parts [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant PracticeBox &box [[buffer(2)]], device const ArmourBone *poses [[buffer(3)]],
        constant float4 &clip [[buffer(4)]], constant float4 *weaponPose [[buffer(5)]],
        device const float4 *loader [[buffer(6)]]) {
    float3 center = box.centerHealth.xyz-f.eyeAspect.xyz;
    float4 status = float4(box.centerHealth.w,box.halfSizeClass.w,box.flash.x,0);
    // Health marker faces the camera and shares the model depth test.
    if (id < 6) {
        const float2 corners[] = {float2(-1,-1),float2(1,-1),float2(-1,1),
                                  float2(-1,1),float2(1,-1),float2(1,1)};
        float2 p = corners[id];
        float size = clamp(length(center)*0.021,0.48,2.4);
        float3 d = center + float3(0,0,box.halfSizeClass.z+0.22) +
                   size*(p.x*f.right.xyz+p.y*0.11*f.up.xyz);
        status.w=1;
        return {projectWorld(d,f),d,float3(0,0,1),p,status};
    }
    ArmourPart part=parts[id-6];
    // A negative travel selects the time-driven idle loop. Otherwise match
    // the forward loop to the distance actually covered by the hitbox.
    float phase=fract((clip.w<0.0 ? f.options.x : clip.w)/clip.z+box.flash.w)*clip.y;
    status.w=-part.uv.z;
    if (part.uv.z==2.0) status.w-=weaponPose[3].w;
    uint count=uint(clip.y), stride=uint(clip.x), node=uint(part.positionBone.w);
    uint i=min(uint(phase),count-1);
    ArmourBone a=poses[i*stride+node], b=poses[((i+1)%count)*stride+node];
    if (dot(a.rotation,b.rotation)<0.0) b.rotation=-b.rotation;
    float4 q=normalize(mix(a.rotation,b.rotation,fract(phase)));
    float3 p=part.positionBone.xyz, n=part.normal.xyz;
    animateLauncher(p,n,uint(part.uv.w),uint(part.normal.w),weaponPose,loader);
    p=boneRotate(q,p)+mix(a.offset.xyz,b.offset.xyz,fract(phase));
    n=boneRotate(q,n);
    float2 cs=box.flash.yz;
    float2x2 turn=float2x2(cs,float2(-cs.y,cs.x));
    float3 d=center+float3(turn*p.xy,p.z-box.halfSizeClass.z);
    float4 clipPosition=projectWorld(d,f);
    if (part.uv.w==1.0 && weaponPose[1].w<0.0) clipPosition=float4(0,0,2,1);
    return {clipPosition,d,float3(turn*n.xy,n.z),part.uv.xy,status};
}

fragment float4 armourFragment(ArmourVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
        texture2d_array<float> skin [[texture(0)]],texture2d_array<float> weapons [[texture(1)]]) {
    if (f.options.z>0.5 && v.delta.z+f.eyeAspect.z<f.water.z) discard_fragment();
    float3 accent=v.status.y<0.5 ? float3(0.02,0.85,1.0) :
                  v.status.y<1.5 ? float3(1.0,0.52,0.02) : float3(1.0,0.09,0.16);
    float3 rgb;
    if (v.status.w>0.5) {
        rgb=float3(0.008,0.012,0.018);
        if (abs(v.uv.x)<0.94 && abs(v.uv.y)<0.64 && v.uv.x+0.94<1.88*v.status.x) rgb=accent;
    } else {
        constexpr sampler tiled(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
        float3 n=normalize(v.normal);
        float rim=pow(1.0-saturate(dot(n,-normalize(v.delta))),4.0);
        float3 albedo=v.status.w < -0.5 ? weapons.sample(tiled,v.uv,uint(round(-v.status.w)-1.0)).rgb :
            skin.sample(tiled,v.uv,0).rgb;
        rgb=albedo*lighting(n,f)+accent*(0.14*rim);
    }
    rgb=mix(rgb,float3(1),0.83*v.status.z);
    return float4(haze(rgb,length(v.delta),f),1);
}

// Grenade DTS 18, lit and depth-tested at its authored scale.
vertex BuildingVertex grenadeVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        device const float4 *mesh [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant float4 *shots [[buffer(2)]], constant float4 *keys [[buffer(3)]],
        constant uint &count [[buffer(4)]]) {
    float4 shot=shots[instance];
    float frame=fract(shot.w)*float(count);
    uint index=min(uint(frame),count-1);
    float4 a=keys[index], b=keys[(index+1)%count];
    if (dot(a,b)<0.0) b=-b;
    float4 q=normalize(mix(a,b,fract(frame)));
    float4 p=mesh[2*id], n=mesh[2*id+1];
    float3 d=shot.xyz-f.eyeAspect.xyz+boneRotate(q,p.xyz);
    return {projectWorld(d,f),float2(p.w,n.w),lighting(boneRotate(q,n.xyz),f),d,0u,0.0};
}

struct DecalVertex {
    float4 position [[position]];
    float2 uv;
    float opacity;
    uint variant [[flat]];
};

vertex DecalVertex decalVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        constant Frame &f [[buffer(1)]], constant float4 *marks [[buffer(2)]]) {
    const float2 corners[]={float2(-1,-1),float2(1,-1),float2(-1,1),
                            float2(1,-1),float2(1,1),float2(-1,1)};
    float4 hit=marks[3*instance], surface=marks[3*instance+1], shape=marks[3*instance+2];
    float3 n=surface.xyz;
    float3 tangent=normalize(cross(n,abs(n.z)<0.95 ? float3(0,0,1) : float3(1,0,0)));
    float3 x=tangent*shape.w+cross(n,tangent)*shape.z;
    float2 offset=corners[id]*shape.xy*0.5;
    float3 d=hit.xyz-f.eyeAspect.xyz;
    float4 clip=projectWorld(d+n*0.001+x*offset.x+cross(n,x)*offset.y,f);
    float opacity=dot(n,d)<0.0 ? smoothstep(0.0,2.0,hit.w) : 0.0;
    return {clip,0.5+corners[id]*float2(0.5,-0.5),opacity,uint(surface.w)};
}

fragment float4 decalFragment(DecalVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]],
        constant uint &base [[buffer(2)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float4 mark=tiles.sample(s,v.uv,base+v.variant);
    return float4(mark.rgb,mark.a*v.opacity);
}

struct SmokeVertex {
    float4 position [[position]];
    float2 uv;
    float4 color;
};

vertex SmokeVertex smokeVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        constant Frame &f [[buffer(1)]],constant float4 *particles [[buffer(2)]]) {
    const float2 corners[]={float2(-1,-1),float2(1,-1),float2(-1,1),
                            float2(1,-1),float2(1,1),float2(-1,1)};
    float4 puff=particles[instance*3];
    float4 color=particles[instance*3+1];
    float4 orientation=particles[instance*3+2];
    float2 cs=orientation.xy;
    if (orientation.w>0.5) {
        // The crescent texture's bright edge points along positive X.
        float2 axis=float2(dot(orientation.xyz,f.right.xyz),dot(orientation.xyz,f.up.xyz));
        cs=length(axis)>0.0001 ? normalize(axis) : float2(1,0);
    }
    float2 p=corners[id];
    float2 offset=float2x2(cs,float2(-cs.y,cs.x))*p*(0.5*puff.w);
    float3 d=puff.xyz-f.eyeAspect.xyz;
    float4 clip=projectWorld(d+offset.x*f.right.xyz+offset.y*f.up.xyz,f);
    color.a*=smoothstep(1.5,5.0,clip.w);
    color.rgb=haze(pow(color.rgb,float3(2.2)),length(d),f);
    return {clip,0.5+p*float2(0.5,-0.5),color};
}

fragment float4 crescentFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    return float4(tiles.sample(s,v.uv,4u).rgb*v.color.rgb*v.color.a,0);
}

fragment float4 grenadeBurstFragment(SmokeVertex v [[stage_in]],
        texture2d_array<float> tiles [[texture(0)]], constant uint &layer [[buffer(2)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float4 texel=tiles.sample(s,v.uv,layer);
    // Dust and smoke use alpha masks. Sparks and bubbles use RGB on black.
    float3 mask=layer<=2u ? float3(texel.a) : texel.rgb;
    return float4(mask*v.color.rgb*v.color.a,0);
}

fragment float4 bubbleFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    return float4(tiles.sample(s,v.uv,5u).rgb*v.color.rgb*v.color.a,0);
}

fragment float4 dropletFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    return float4(tiles.sample(s,v.uv,6u).rgb*v.color.rgb*v.color.a,0);
}

vertex SmokeVertex splashVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        constant Frame &f [[buffer(1)]],constant float4 *rings [[buffer(2)]]) {
    const float2 corners[]={float2(0,0),float2(1,0),float2(0,1),
                            float2(1,0),float2(1,1),float2(0,1)};
    float4 ring=rings[instance*3], color=rings[instance*3+1], shape=rings[instance*3+2];
    float2 corner=corners[id%6];
    float u=(float(id/6)+corner.x)/shape.z;
    float angle=2.0*M_PI_F*u;
    float2 radial=float2(cos(angle),sin(angle))*ring.w*mix(0.5,1.0,corner.y);
    float3 d=ring.xyz-f.eyeAspect.xyz+float3(radial,shape.x*corner.y);
    color.rgb=haze(pow(color.rgb,float3(2.2)),length(d),f);
    return {projectWorld(d,f),float2(u*shape.y,1.0-corner.y),color};
}

fragment float4 splashFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    return float4(tiles.sample(s,v.uv,7u).rgb*v.color.rgb*v.color.a,0);
}

fragment float4 smokeFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]],
                              constant uint &layer [[buffer(2)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float alpha=tiles.sample(s,v.uv,layer).a*v.color.a;
    return float4(v.color.rgb,alpha);
}

// The shockwave follows the same diagonal split as terrainVertex.
float waveGround(device const float *h, float2 grid) {
    float2 g=clamp(grid,0.0,256.0);
    uint2 p=uint2(g);
    float2 q=fract(g);
    float a=heightAt(h,p), b=heightAt(h,p+uint2(1,0));
    float c=heightAt(h,p+uint2(0,1)), d=heightAt(h,p+uint2(1));
    return q.x+q.y<=1.0 ? a+(b-a)*q.x+(c-a)*q.y :
                          d+(c-d)*(1.0-q.x)+(b-d)*(1.0-q.y);
}

struct Wave {
    uint segments, rows;
    float life, middle, velocity, acceleration, width, height, wrap, curve;
    uint underwater;
    float padding;
    float4 colors[3];
};
struct WaveVertex {
    float4 position [[position]];
    float2 uv, grid;
    float4 color;
};

vertex WaveVertex waveVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        device const float *h [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant float4 *impacts [[buffer(2)]], constant Wave &w [[buffer(3)]],
        device const uchar *holes [[buffer(4)]]) {
    float4 impact=impacts[instance];
    float2 center=(impact.xy-f.originSpacing.xy)/f.originSpacing.w;
    float ground=f.originSpacing.z+waveGround(h,center);
    float2 river=impact.xy-f.water.xy;
    bool submerged=all(river>=0.0) && all(river<f.extent.xy) && impact.z<f.water.z;
    // Only the underwater wave can originate below the river surface.
    if (any(center<0.0) || any(center>=256.0) || abs(ground-impact.z)>0.1 ||
        submerged!=(w.underwater!=0) || holes[uint(center.y)*256+uint(center.x)])
        return {float4(0,0,-1,1),float2(0),float2(0),float4(0)};
    const float2 corners[]={float2(0,0),float2(1,0),float2(0,1),
                            float2(1,0),float2(1,1),float2(0,1)};
    float2 uv=(float2((id/6)%w.segments,(id/6)/w.segments)+corners[id%6])
              /float2(w.segments,w.rows);
    float age=impact.w, t=saturate(age/w.life);
    float front=max(0.0,age*(w.velocity+0.5*w.acceleration*age));
    float radius=front+min(w.width,2.0*front)*(uv.y-0.5);
    float angle=6.2831853*uv.x;
    float2 xy=impact.xy+radius*float2(cos(angle),sin(angle));
    float2 grid=(xy-f.originSpacing.xy)/f.originSpacing.w;
    float ridge=pow(max(0.0,sin(3.14159265*uv.y)),w.curve);
    float z=f.originSpacing.z+waveGround(h,grid)+0.04+w.height*ridge;
    float4 color=t<w.middle ? mix(w.colors[0],w.colors[1],t/w.middle)
                           : mix(w.colors[1],w.colors[2],(t-w.middle)/(1.0-w.middle));
    float3 delta=float3(xy,z)-f.eyeAspect.xyz;
    color.a*=1.0-smoothstep(f.fog.w,f.direction.w,length(delta));
    return {projectWorld(delta,f),uv*float2(w.wrap,1),grid,color};
}

fragment float4 waveFragment(WaveVertex v [[stage_in]],
        texture2d_array<float> tiles [[texture(0)]], device const uchar *holes [[buffer(0)]]) {
    if (any(v.grid<0.0) || any(v.grid>=256.0) || holes[uint(v.grid.y)*256+uint(v.grid.x)])
        discard_fragment();
    constexpr sampler s(coord::normalized,s_address::repeat,t_address::clamp_to_edge,
                        filter::linear,mip_filter::linear);
    // Both original images are opaque with white at the leading edge.
    float2 uv=float2(v.uv.x,1.0-v.uv.y);
    float4 ripple=tiles.sample(s,uv,2u);
    float4 ramp=tiles.sample(s,float2(0.5,uv.y),3u);
    float fade=smoothstep(0.0,0.2,v.uv.y)*(1.0-smoothstep(0.85,1.0,v.uv.y));
    return float4((ripple.rgb+ramp.rgb*0.5)*v.color.rgb*(v.color.a*fade),0);
}

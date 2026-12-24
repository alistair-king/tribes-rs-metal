#include <metal_stdlib>
using namespace metal;

struct Frame {
    float4 originSpacing;
    float4 eyeAspect;
    float4 right; // xyz camera right, w near plane
    float4 up;
    float4 forward; // xyz direction, w vertical projection scale
    float4 fog, direction, sun, ambient, cloudHeight, cloudX, cloudY, wind, water, extent, tile, oceanFog;
    float4 pools[9][3];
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
    float4 weights, extra;
    float2 uv;
    float3 normal;
    float3 delta;
};

float4 projectWorld(float3 d, constant Frame &f) {
    float z = dot(d,f.forward.xyz);
    float nearPlane=f.right.w;
    return float4(dot(d,f.right.xyz)*f.forward.w/f.eyeAspect.w,
                         dot(d,f.up.xyz)*f.forward.w, (z-nearPlane)*4000.0/(4000.0-nearPlane), z);
}

float heightAt(device const float *h, uint2 p) {
    return h[(p.x & 255u) + 256u * (p.y & 255u)];
}

vertex Vertex terrainVertex(uint id [[vertex_id]], device const float *h [[buffer(0)]],
                            constant Frame &f [[buffer(1)]], device const uchar4 *layers [[buffer(2)]],
                            device const uchar *holes [[buffer(3)]]) {
    const uint2 corners[] = {uint2(0,0), uint2(1,0), uint2(0,1),
                             uint2(1,0), uint2(1,1), uint2(0,1)};
    // Keep a single 256-square window centred on the camera. Only the sample
    // indices wrap. Positions and texture coordinates stay continuous at seams.
    float stepSize = f.originSpacing.w;
    int2 start=int2(floor((f.eyeAspect.xy-f.originSpacing.xy)/stepSize))-128;
    int2 cell=start+int2((id/6)%256,id/1536);
    int2 grid=cell+int2(corners[id%6]);
    uint2 p=uint2(grid)&255u;
    float3 world = f.originSpacing.xyz + float3(float2(grid) * stepSize, heightAt(h,p));
    float3 n = float3(heightAt(h,p-uint2(1,0))-heightAt(h,p+uint2(1,0)),
                      heightAt(h,p-uint2(0,1))-heightAt(h,p+uint2(0,1)), 2*stepSize);
    float3 d = world - f.eyeAspect.xyz;
    float4 clip = projectWorld(d, f);
    uint2 square=uint2(cell)&255u;
    if (holes[square.x+256*square.y]) clip = float4(0,0,-1,1);
    uint offset=2*(p.x+256*p.y);
    float4 low=float4(layers[offset]), high=float4(layers[offset+1]);
    float sum=max(dot(low+high,float4(1.0)),1.0);
    return {clip,low/sum,high/sum,float2(grid),normalize(n),d};
}

fragment float4 terrainFragment(Vertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]],
                                 constant Frame &f [[buffer(1)]]) {
    if (f.options.z > 0.5 && v.delta.z + f.eyeAspect.z < f.water.z) discard_fragment();
    constexpr sampler tiled(coord::normalized, address::repeat, filter::linear, mip_filter::linear);
    // Provisional tiling in grid cells. The last slice is the mission detail map.
    float3 surface = float3(0.0);
    uint count=tiles.get_array_size()-1;
    for (uint i=0; i<count; ++i) {
        float weight=i<4 ? v.weights[i] : v.extra[i-4];
        surface += weight * tiles.sample(tiled, v.uv / 8.0, i).rgb;
    }
    float detail = tiles.sample(tiled, v.uv, count).r;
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
    float2 lightUV;
    float lightLayer [[flat]];
};

float3 boneRotate(float4 q, float3 p);

vertex BuildingVertex buildingVertex(uint id [[vertex_id]],
                                    constant uchar *jointDamage [[buffer(13)]],
                                    constant uchar *padDamage [[buffer(14)]],
                                    constant uint4 &nexusLayers [[buffer(12)]],
                                    constant uint *hiddenPickups [[buffer(11)]],
                                    constant float4 *deploy [[buffer(10)]],
                                    constant uint *interiorAlarms [[buffer(9)]],
                                    device const uint *stationPower [[buffer(8)]],
                                    constant uint4 &blink [[buffer(6)]],
                                    constant float4 *station [[buffer(7)]],
                                    device const float4 *keys [[buffer(4)]],
                                    constant float4 *origins [[buffer(5)]],
                                    constant uint4 &power [[buffer(3)]],
                                    device const float4 *mesh [[buffer(0)]],
                                    constant Frame &f [[buffer(1)]]) {
    float4 point = mesh[3*id];
    float4 material = mesh[3*id+1];
    float3 d = point.xyz - f.eyeAspect.xyz;
    float4 normal = mesh[3*id+2];
    uint layers = uint(abs(normal.w));
    uint sources = layers >> 16;
    bool alarm = false;
    if (sources != 0) {
        if (blink.w != 0) {
            uint interior = uint(fract(point.w) * 8192.0);
            uint word = interior >> 5;
            alarm = word < blink.w && (interiorAlarms[word] & (1u << (interior & 31u))) != 0;
        } else {
            // Free camera has no live simulation. Preview the selected outage.
            uint active = popcount(sources & ~power.x);
            alarm = ((power.y >> active) & 1u) != 0;
        }
    }
    float layer = float((layers >> (alarm ? 8 : 0)) & 255u);
    float3 illumination = lighting(normal.xyz, f);
    if (normal.w == 0 && material.z == 0 && material.w >= 128 && material.w < 384) {
        uint item=uint(material.w)-128;
        if (hiddenPickups[item>>5] & (1u<<(item&31))) d=float3(0);
        material.w=0;
    }
    if (layers == 0 && material.z == 0 && material.w >= 2 && material.w < 122) {
        uint joint=2*(uint(material.w)-2);
        float4 q=deploy[joint], shift=deploy[joint+1];
        bool wreck = fract(material.w)>0.25;
        if ((!wreck && uint(normal.w*16)>jointDamage[joint/2]) || shift.w<0 || (shift.w==0 && fract(material.w)==0.25) || wreck!=(shift.w==2.0)) d=float3(0);
        else if (!wreck && shift.w>0) {
            d=boneRotate(q,point.xyz)+shift.xyz-f.eyeAspect.xyz;
            illumination=lighting(boneRotate(q,normal.xyz),f)*min(1.f,shift.w);
        }
        uint image=uint(fract(point.w)*8);
        // Hunters tags only the cloth. The pole keeps its original material.
        if (image==7 && shift.w>=3) point.w=floor(point.w)+shift.w-2;
        if (image>0 && image<=4 && shift.w>0) {
            point.w=float(nexusLayers[image-1]);
            illumination=float3(shift.w);
        }
        material.w=0;
    }
    if (layers == 0 && material.z == 0 && material.w < 0) {
        uint tag = uint(-material.w);
        uint stationIndex = (tag >> 11) - 1u;
        uint bank = stationIndex >> 5;
        bool destroyed = bank < blink.z && (stationPower[blink.z + bank] & (1u << (stationIndex & 31u))) != 0;
        bool hulk = (tag & 1u) != 0;
        uint group = (tag >> 8) & 7u;
        uint joint = group & 3u;
        if ((tag >> 11) == uint(station[0].w)) {
            if (joint == 1 || joint == 2) {
                float4 q=station[2*joint-1];
                float3 origin=station[0].xyz;
                d=origin+boneRotate(q,point.xyz-origin)+station[2*joint].xyz-f.eyeAspect.xyz;
                illumination=lighting(boneRotate(q,normal.xyz),f);
            } else if (joint == 3) {
                illumination *= station[2].w;
            }
        }
        if (group & 4u) {
            uint outage = power.x & 255u;
            uint bit = blink.z ? stationIndex : outage;
            uint word = blink.z ? (stationIndex >> 5) : stationIndex * 8u + (outage >> 5);
            uint limit = blink.z ? blink.z : blink.y * 8u;
            uint flags = word < limit ? stationPower[word] : 0u;
            point.w = float(blink.x);
            illumination = float3((flags & (1u << (bit & 31u))) != 0 ? 1.0 : 0.0);
        }
        uint stage=bank<blink.z ? (padDamage[stationIndex/2] >> (4u*(stationIndex&1u))) & 15u : 0u;
        if (hulk != destroyed || (!hulk && uint(normal.w*16)>stage)) d=float3(0);
    }
    if (layers == 0 && material.z != 0) {
        uint bit = uint(abs(material.z));
        bool wreck = (bit & power.z) != 0;
        // Decals encode the first visible frame in the fractional part
        // of the unused lightmap slot. Cull after panel motion below.
        uint stage = (power.w >> (4*ctz(bit))) & 15u;
        bool hidden = wreck != (material.z < 0) || (!wreck && stage < uint(normal.w*16));
        // Power controls lamps and motion. The casing always receives normal scene lighting.
        bool powered = (bit & power.x)==0;
        if (material.w<0 && !powered) d=float3(0);
        if (!wreck && powered && material.w!=0) {
            // Each channel has 59 pairs of float4s, indexed from one.
            float4 origin=origins[ctz(bit)];
            float frame=fract(origin.w)*59.0;
            uint i=uint(frame), base=uint(abs(material.w))-1;
            uint a=2*(base+i), b=2*(base+(i+1)%59);
            float4 shift=mix(keys[a+1],keys[b+1],fract(frame));
            if (material.w<0) {
                illumination=float3(shift.w);
            } else {
                float4 qa=keys[a], qb=keys[b];
                if (dot(qa,qb)<0) qb=-qb;
                float4 q=normalize(mix(qa,qb,fract(frame)));
                d=origin.xyz+boneRotate(q,point.xyz-origin.xyz)+shift.xyz-f.eyeAspect.xyz;
                illumination=lighting(boneRotate(q,normal.xyz),f);
            }
        }
        if (hidden) d = float3(0);
    }
    return {projectWorld(d, f), material.xy, illumination, d, uint(point.w),
            normal.w == 0 && material.z == 0 ? material.w : 0.0, material.zw, copysign(layer, normal.w)};
}

fragment float4 markFragment(BuildingVertex v [[stage_in]],
                            texture2d_array<float> tiles [[texture(0)]],
                            constant Frame &f [[buffer(1)]]) {
    if (f.options.z > 0.5 && v.delta.z + f.eyeAspect.z < f.water.z) discard_fragment();
    constexpr sampler projected(address::clamp_to_zero, filter::linear, mip_filter::linear);
    float4 ink = tiles.sample(projected, v.uv, v.layer);
    if (ink.a <= 0) discard_fragment();
    float3 color = ink.rgb * v.light / ink.a;
    return float4(haze(oceanHaze(color, v.delta, f),length(v.delta),f)*ink.a, ink.a);
}

vertex BuildingVertex stationVertex(uint id [[vertex_id]],
                                     device const float4 *vertices [[buffer(0)]],
                                     constant Frame &f [[buffer(1)]]) {
    float4 p=vertices[2*id], uv=vertices[2*id+1];
    float3 d=p.xyz-f.eyeAspect.xyz;
    return {projectWorld(d,f),uv.xy,float3(uv.z),d,uint(p.w),0,float2(0),0};
}

// Generator lamps use additive material flags. Fade only their contribution.
fragment float4 powerFragment(BuildingVertex v [[stage_in]],
                              texture2d_array<float> tiles [[texture(0)]],
                              constant Frame &f [[buffer(1)]]) {
    if (f.options.z > 0.5 && v.delta.z + f.eyeAspect.z < f.water.z) discard_fragment();
    constexpr sampler tiled(address::repeat,filter::linear,mip_filter::linear);
    float3 rgb=tiles.sample(tiled,v.uv,v.layer).rgb*v.light;
    float distance=length(v.delta);
    return float4(haze(oceanHaze(rgb,v.delta,f),distance,f)-
                  haze(oceanHaze(float3(0),v.delta,f),distance,f),0);
}

fragment float4 buildingFragment(BuildingVertex v [[stage_in]],
                                 texture2d_array<float> lightmaps [[texture(2)]],
                                 constant uint &baked [[buffer(2)]],
                                 texture2d_array<float> tiles [[texture(0)]],
                                 constant Frame &f [[buffer(1)]]) {
    if (f.options.z > 0.5 && v.delta.z + f.eyeAspect.z < f.water.z) discard_fragment();
    constexpr sampler tiled(coord::normalized, address::repeat, filter::linear, mip_filter::linear);
    float4 texel = tiles.sample(tiled, v.uv, v.layer);
    if (v.cutout > 0.5 && texel.a < 0.4) discard_fragment();
    float3 light = v.light;
    if (baked && v.lightLayer != 0) {
        constexpr sampler chart(coord::normalized, address::clamp_to_edge, filter::linear);
        float3 irradiance = lightmaps.sample(chart, v.lightUV, uint(abs(v.lightLayer))-1, level(0)).rgb;
        light = v.lightLayer < 0 ? light + irradiance : irradiance;
    }
    float3 color = texel.rgb * light;
    return float4(haze(oceanHaze(color, v.delta, f), length(v.delta), f), 1);
}

float waterHeight(float2 xy, constant Frame &f) {
    float surface = -INFINITY;
    if (f.extent.x>0 && all(xy>=f.water.xy) && all(xy<f.water.xy+f.extent.xy))
        surface=f.water.z;
    for (uint i=0; i<9 && f.pools[i][1].x>0; i++) {
        float3 pool=f.pools[i][0].xyz;
        if (all(xy>=pool.xy) && all(xy<pool.xy+f.pools[i][1].xy))
            surface=max(surface,pool.z);
    }
    return surface;
}
bool inWater(float3 world, constant Frame &f) {
    return f.water.w>0 && world.z<waterHeight(world.xy,f);
}

vertex BuildingVertex casingVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        device const float4 *mesh [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant float4 *poses [[buffer(2)]]) {
    // Casings select a pose per instance. Debris selects one per rigid part.
    instance += uint(mesh[3*id+1].w);
    float4 center=poses[3*instance];
    float3 x=poses[3*instance+1].xyz, y=poses[3*instance+2].xyz;
    float3x3 rotation=float3x3(x,y,cross(x,y));
    float3 d=center.xyz-f.eyeAspect.xyz+rotation*mesh[3*id].xyz;
    float3 normal=rotation*mesh[3*id+2].xyz;
    return {projectWorld(d,f),mesh[3*id+1].xy,lighting(normal,f),d,uint(mesh[3*id].w),center.w,float2(0),0};
}

fragment float4 casingFragment(BuildingVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
        constant uint &wet [[buffer(2)]], texture2d_array<float> tiles [[texture(0)]]) {
    if (inWater(v.delta+f.eyeAspect.xyz,f)!=(wet!=0)) discard_fragment();
    constexpr sampler s(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    float3 rgb=tiles.sample(s,v.uv,v.layer).rgb*v.light;
    return float4(haze(oceanHaze(rgb,v.delta,f),length(v.delta),f),v.cutout);
}

struct SkyVertex {
    float4 position [[position]];
    float3 ray;
};

vertex SkyVertex skyVertex(uint id [[vertex_id]], constant Frame &f [[buffer(1)]]) {
    float2 xy = float2(id == 1 ? 3.0 : -1.0, id == 2 ? 3.0 : -1.0);
    float3 ray = f.forward.xyz + (xy.x*f.eyeAspect.w*f.right.xyz + xy.y*f.up.xyz)/f.forward.w;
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
        float2 drift = float2(f.cloudX[i], f.cloudY[i]) * (f.options.x * 32.0);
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
                              texture2d<float> reflected [[texture(2)]], constant uint &useMirror [[buffer(2)]]) {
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
    float3 surface = mix((base+ripple)*0.5,useMirror ? mix(mirror,env,0.15) : env,amount);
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
    const float pitch = 0.08;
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
    float3 p = launcherRotate(point,f.options.w) + float3(0.205,0.68-recoil*0.10,
                                              -0.47+bob+0.038*recoil-0.10*reload-0.40*motion.z);
    // Leave room above the longer barrels for the reticle.
    if (f.options.w==10.0) p += float3(0.24,0.48,-0.35);
    if (f.options.w==11.0 || f.options.w==9.0 || f.options.w==8.0) p += float3(0.10,0.0,-0.12);
    if (f.options.w==7.0) p += float3(0.11,0.0,-0.12);
    if (f.options.w==6.0) p += float3(0.08,0.0,-0.10);
    if (f.options.w==5.0) p += float3(0.08,0.0,-0.22);
    if (f.options.w==4.0) p += float3(0.17,0.04,-0.14);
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
    if (f.options.w==4.0) {
        uint base=uint(mesh[3*id+2].w);
        for (uint track=0;track<2;track++) {
            float duration=loader[2*base+1].w;
            float key=track==0 ? 15.0*saturate(gun.x/duration) : 18.0*fract(gun.y/duration);
            uint i=uint(key);
            uint next=track==0 ? min(i+1,15u) : (i+1)%18;
            uint a=2*(base+i), b=2*(base+next);
            float4 qa=loader[a], qb=loader[b];
            if (dot(qa,qb)<0.0) qb=-qb;
            float4 q=normalize(mix(qa,qb,fract(key)));
            p=boneRotate(q,p)+mix(loader[a+1].xyz,loader[b+1].xyz,fract(key));
            n=boneRotate(q,n);
            base+=16;
        }
    } else if (f.options.w==3.0 && gun.x>0.0) {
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
        constant Tracer *styles [[buffer(3)]]) {
    uint style=uint(segments[instance*2+1].w);
    constant Tracer &t=styles[style];
    const float2 corners[]={float2(-1,-1),float2(1,-1),float2(-1,1),
                            float2(1,-1),float2(1,1),float2(-1,1)};
    float2 p=corners[id%6];
    bool endOn=id>=6;
    float4 tip=segments[instance*2];
    float3 head=tip.xyz-f.eyeAspect.xyz;
    float3 tail=segments[instance*2+1].xyz-f.eyeAspect.xyz;
    // Offset the visible beam toward the rifle without changing the eye ray.
    if (style>=2u && style<6u && length(head-tail)>0.001) {
        float3 aim=normalize(head-tail);
        float3 right=cross(aim,float3(0,0,1));
        right=length(right)>0.001 ? normalize(right) : float3(1,0,0);
        tail+=(0.24*right-0.27*cross(right,aim)+0.85*aim)*min(length(head-tail),1.0);
    }
    float3 path=head-tail;
    float span=length(path);
    float front=dot(head,f.forward.xyz), back=dot(tail,f.forward.xyz);
    TracerVertex hidden={float4(0,0,-1,1),float2(0),float3(0),float4(0),0u};
    if (style==7u || style==9u || style==11u) {
        if (front<=0.15) return hidden;
        float4 clip=projectWorld(head,f);
        float2 offset=p;
        if (endOn) {
            float angle=6.2831853*float(id/6-1)/float(t.renderCross)+f.options.x;
            float2 axis=float2(cos(angle),sin(angle));
            // Fit each Spider ray to its angular sector so the additive
            // sprites do not stack into a solid disc as numFlares rises.
            float halfWidth=style==11u ? sin(M_PI_F/float(t.renderCross)) : 0.5;
            offset=axis*(p.y+1.0)+float2(-axis.y,axis.x)*(p.x*halfWidth);
        }
        float radius=style==11u ? 0.5*t.width : t.width;
        clip.xy+=offset*radius/float2(f.eyeAspect.w,1);
        return {clip,0.5+p*0.5,tip.xyz,float4(t.color.rgb,tip.w),15u+uint(endOn)};
    }
    if (span<0.00001 || max(front,back)<=0.15) return hidden;
    float alignment=abs(dot(path/span,head/max(length(head),0.001)));
    if (endOn && style==5u) {
        // Keep the designation visible at long range and just clear of the hit surface.
        if (t.renderCross==0 || front<=0.15) return hidden;
        float3 spot=head-normalize(head)*0.035;
        float4 clip=projectWorld(spot,f);
        float radius=max(t.width,8.0*clip.w/max(t.viewportHeight,1.0));
        clip.xy+=p*radius/float2(f.eyeAspect.w,1);
        return {clip,0.5+p*0.5,tip.xyz,t.color,12u};
    }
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
    if (style==5u) uv.x=(u-fract(f.options.x*t.crossSize))/t.crossCos+0.5;
    else if (style>=3u && style<6u) uv.x=(u*span-f.options.x*t.crossSize)*t.crossCos;
    float opacity=t.color.a*tip.w*smoothstep(0.15,1.0,clip.w);
    return {clip,uv,d+f.eyeAspect.xyz,float4(t.color.rgb,opacity),(style==10u ? 17u : style==6u || style==8u ? 13u : style*2u)+uint(endOn)};
}

fragment float4 tracerFragment(TracerVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
        constant uint &wet [[buffer(2)]], texture2d_array<float> images [[texture(0)]]) {
    // A single tracer can span both passes when the bullet enters water.
    if (inWater(v.world,f)!=(wet!=0)) discard_fragment();
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    if (v.layer==15u || v.layer==16u) {
        float4 flare=images.sample(s,v.uv,v.layer);
        return float4(v.tint.rgb*(flare.rgb*flare.a)*v.tint.a,0);
    }
    if (v.layer==12u) {
        float4 flare=images.sample(s,v.uv,12u);
        return float4(v.tint.rgb*flare.r*flare.a,0);
    }
    if (v.layer==10u) {
        float4 beam=images.sample(s,float2(0.5,v.uv.y),10u);
        float4 pulse=images.sample(s,v.uv,11u);
        float intensity=beam.r*beam.a;
        if (v.uv.x>=0.0 && v.uv.x<=1.0) intensity+=pulse.r*pulse.a;
        return float4(v.tint.rgb*intensity*v.tint.a,0);
    }
    if (v.layer==6u || v.layer==8u) {
        constexpr sampler wrap(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
        float4 beam=images.sample(wrap,v.uv,v.layer);
        float4 spark=images.sample(wrap,float2(-v.uv.x,v.uv.y),v.layer+1u);
        return float4((beam.rgb*beam.a+spark.rgb*spark.a)*v.tint.a,0);
    }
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
        clip.xy+=float2x2(c,s,-s,c)*(p*size)*scale*f.forward.w;
        return {clip,uv,effect.w*2.2,weapon==1u ? 40u : 36u,weapon};
    }
    bool blast = effect.w<0.0;
    float progress = blast ? saturate(1.0+effect.w/motion.x) : 0.0;
    float4 clip = projectWorld(d,f);
    float size = blast ? 1.5+4.0*smoothstep(0.0,0.5,progress) : 0.43;
    float intensity = blast ? 1.6*(1.0-smoothstep(0.65,1.0,progress)) : smoothstep(1.2,4.0,clip.w);
    uint layer = blast ? 7u+min(27u,uint(progress*28.0)) : 35u;
    if (kind==7u && blast) {
        size=mix(motion.y,motion.z,progress);
        layer=min(33u,uint(progress*34.0));
    }
    if (kind==9u) { layer=92u; size=mix(0.45,1.3,progress); }
    if (kind==8u || kind==10u) {
        layer=blast ? 82u+min(5u,uint(progress*6.0)) : 72u+uint(f.options.x*30.0)%10u;
        size=blast ? mix(1.0,3.5,smoothstep(0.0,0.65,progress)) : 0.72;
    }
    if (kind==3u && blast) {
        if (motion.y<0.5) layer=41u+min(27u,uint(progress*28.0));
        size*=2.0;
    }
    clip.xy += p*scale*f.forward.w*size;
    if (blast && kind!=7u && motion.z>0 && clip.w>0.15) {
        float front=max(0.15,clip.w*(1.0-motion.z/max(length(d),0.15)));
        clip.z=(front-0.15)*4000.0/3999.85*(clip.w/front);
    } else {
        clip.z -= 0.00005*clip.w;
    }
    return {clip,uv,intensity,layer,kind};
}

// Join the first-person muzzle to the centre ray. The two extra quads
// use the beam's flare texture at the emitter and the contact.
vertex EffectVertex repairVertex(uint id [[vertex_id]], uint instance [[instance_id]],
                                constant Frame &f [[buffer(1)]], constant float4 &gun [[buffer(2)]],
                                constant float4 *params [[buffer(3)]], constant float4 *beamPoints [[buffer(4)]]) {
    const float2 corners[] = {float2(-1,-1),float2(1,-1),float2(-1,1),
                              float2(1,-1),float2(1,1),float2(-1,1)};
    float2 p=corners[id], uv=0.5+0.5*p;
    bool world=beamPoints[0].w>0;
    float4 tip=world ? projectWorld(beamPoints[0].xyz-f.eyeAspect.xyz,f) :
                       launcherProject(params[0].xyz,gun.xzw,0,f);
    float4 contact=world ? projectWorld(beamPoints[1].xyz-f.eyeAspect.xyz,f) :
                           float4(0,0,0,max(0.3,gun.y));
    float2 aspect=float2(1.0/f.eyeAspect.w,1);
    float2 start=tip.xy/tip.w/aspect;
    float4 settings=params[1];
    float t=(float(instance)+uv.x)/settings.y;
    bool flare=instance>=uint(settings.y);
    if (flare) t=instance==uint(settings.y) ? 0.0 : 1.0;
    float dist=max(0.3,gun.y);
    float depth=mix(tip.w,contact.w,t);
    float2 center=mix(tip.xy,contact.xy,t)/aspect/depth;
    float width=settings.x*f.forward.w/depth;
    float2 axis=start-contact.xy/contact.w/aspect;
    float2 side=float2(-axis.y,axis.x)/max(length(axis),0.00001);
    float phase=f.options.x*settings.w;
    float2 offset=p*width*1.15;
    if (!flare) {
        float ripple=sin(t*28.0-phase)*sin(t*3.14159);
        offset=side*width*(p.y*0.52+ripple*0.22);
        uv.x=t*dist*settings.z-phase*0.1;
    }
    return {float4((center+offset)*aspect,world ? mix(tip.z,contact.z,t)/depth : 0.035,1),uv,flare ? 0.95 : 1.1,flare ? 71u : 70u,6u};
}

fragment float4 effectFragment(EffectVertex v [[stage_in]], texture2d_array<float> images [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float2 q=v.uv-0.5;
    if (v.kind==7u) {
        uint layer=images.get_array_size()-37u+v.layer;
        return float4(images.sample(s,v.uv,layer).rgb*v.intensity,0);
    }
    if (v.kind==6u) {
        constexpr sampler beam(coord::normalized,address::repeat,filter::linear);
        float3 red=images.sample(beam,v.uv,v.layer).rgb;
        return float4(red*v.intensity,0);
    }
    float3 color=images.sample(s,v.uv,v.layer).rgb;
    if (v.kind!=0u && v.kind!=3u && v.kind!=8u && v.kind!=9u) {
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

vertex ArmourVertex dropVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        device const ArmourPart *parts [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant float4 *drops [[buffer(2)]], constant float4 &pivot [[buffer(3)]],
        device const ArmourBone *poses [[buffer(4)]],
        constant ArmourBone *aim [[buffer(5)]]) {
    ArmourPart part=parts[id];
    bool mounted=pivot.w>0;
    float4 drop=drops[mounted ? 3*instance : instance];
    float layer=part.uv.z, state=-1, flash=0;
    float3 p=part.positionBone.xyz-pivot.xyz, normal=part.normal.xyz;
    if (mounted) {
        float4 key=drops[3*instance+2];
        uint base=uint(part.normal.w);
        ArmourBone a=poses[base+uint(key.x)], b=poses[base+uint(key.y)];
        if (pivot.w==3 && key.w>0) {
            a=aim[uint(key.w)-1+uint(part.positionBone.w)];
            b=a;
            key.w=0;
        }
        if (dot(a.rotation,b.rotation)<0) b.rotation=-b.rotation;
        float4 q=normalize(mix(a.rotation,b.rotation,key.z));
        float4 offset=mix(a.offset,b.offset,key.z);
        p=boneRotate(q,p)+offset.xyz;
        normal=boneRotate(q,normal);
        drop.w*=offset.w;
        flash=drops[3*instance+1].w;
        if (key.w<0) state=-2;
        if (part.uv.w>0 && key.w>0) layer=key.w;
        // Rotate the sensor's local Z onto its mounting surface.
        float3 n=drops[3*instance+1].xyz;
        if (pivot.w==3) {
            float4 rotation=drops[3*instance+1];
            p=boneRotate(rotation,p);
            normal=boneRotate(rotation,normal);
            flash=0;
        } else if (pivot.w==2) {
            float2x2 yaw=float2x2(float2(n.y,-n.x),n.xy);
            p.xy=yaw*p.xy;
            normal.xy=yaw*normal.xy;
        } else {
        float3 axis=float3(-n.y,n.x,0);
        float sine=length(axis);
        axis=sine>0.00001 ? axis/sine : float3(1,0,0);
        p=p*n.z+cross(axis,p)*sine+axis*dot(axis,p)*(1-n.z);
        normal=normal*n.z+cross(axis,normal)*sine+axis*dot(axis,normal)*(1-n.z);
        }
    } else {
        float2 cs=drops[1].xy;
        float2x2 yaw=float2x2(float2(cs.x,-cs.y),float2(cs.y,cs.x));
        p.xy=yaw*p.xy;
        normal.xy=yaw*normal.xy;
    }
    float3 d=drop.xyz-f.eyeAspect.xyz+p;
    return {projectWorld(d,f),d,normal,part.uv.xy,float4(drop.w,state,flash,-layer)};
}

vertex ArmourVertex armourVertex(uint id [[vertex_id]],
        device const ArmourPart *parts [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant PracticeBox &box [[buffer(2)]], device const ArmourBone *poses [[buffer(3)]],
        constant float4 &clip [[buffer(4)]], constant float4 *weaponPose [[buffer(5)]],
        device const float4 *loader [[buffer(6)]], constant float4 &style [[buffer(7)]],
        constant float4 &marker [[buffer(8)]], constant float2 &head [[buffer(9)]]) {
    float3 center = box.centerHealth.xyz-f.eyeAspect.xyz;
    float4 status = float4(box.centerHealth.w,box.halfSizeClass.w,box.flash.x,0);
    // A negative travel selects the time-driven idle loop. Otherwise match
    // the forward loop to the distance actually covered by the hitbox.
    float phase=fract((clip.w<0.0 ? f.options.x : clip.w)/clip.z+box.flash.w)*clip.y;
    uint count=uint(clip.y), stride=uint(clip.x), node=id<6 ? uint(head.x) : uint(parts[id-6].positionBone.w);
    uint i=min(uint(phase),count-1);
    ArmourBone a=poses[i*stride+node], b=poses[((i+1)%count)*stride+node];
    float2 cs=box.flash.yz;
    float2x2 turn=float2x2(cs,float2(-cs.y,cs.x));
    // Team marker faces the camera and shares the model depth test.
    if (id < 6) {
        const float2 corners[] = {float2(-1,-1),float2(1,-1),float2(-1,1),
                                  float2(-1,1),float2(1,-1),float2(1,1)};
        float2 p = corners[id];
        float3 d=center+float3(0,0,box.halfSizeClass.z+style.w);
        float4 projected=projectWorld(d,f);
        float scale=max(marker.z,1.0-length(d)/marker.w);
        // Keep the distant projection. Up close, limit the gap above the
        // animated helmet to half the icon height, even when zoomed.
        float3 joint=mix(a.offset.xyz,b.offset.xyz,fract(phase));
        float4 top=projectWorld(center+float3(turn*joint.xy,joint.z+head.y-box.halfSizeClass.z),f);
        if (top.w>0 && projected.w>0) {
            float gap=projected.y/projected.w-top.y/top.w;
            float limit=marker.y*scale;
            if (gap>limit) {
                projected.xy=mix(top.xy/top.w,projected.xy/projected.w,limit/gap)*projected.w;
            }
        }
        projected.xy+=(p+float2(0,1))*marker.xy*scale*projected.w;
        // The top of the source image is the tip. Anchor it over the head.
        return {projected,d,float3(0,0,1),p*0.5+0.5,float4(style.xyz,1)};
    }
    ArmourPart part=parts[id-6];
    status.w=-part.uv.z;
    if (part.uv.z==2.0) status.w-=weaponPose[3].w;
    if (dot(a.rotation,b.rotation)<0.0) b.rotation=-b.rotation;
    float4 q=normalize(mix(a.rotation,b.rotation,fract(phase)));
    float3 p=part.positionBone.xyz, n=part.normal.xyz;
    animateLauncher(p,n,uint(part.uv.w),uint(part.normal.w),weaponPose,loader);
    p=boneRotate(q,p)+mix(a.offset.xyz,b.offset.xyz,fract(phase));
    n=boneRotate(q,n);
    float3 d=center+float3(turn*p.xy,p.z-box.halfSizeClass.z);
    float4 clipPosition=projectWorld(d,f);
    if (part.uv.w==1.0 && weaponPose[1].w<0.0) clipPosition=float4(0,0,2,1);
    return {clipPosition,d,float3(turn*n.xy,n.z),part.uv.xy,status};
}

// Local feedback only. Sample the supplied cloak pattern twice in opposing
// directions, leaving the world visible through the moving silhouette.
float4 cloakSurface(float2 pixel, float t, float edge, texture2d_array<float> tiles) {
    constexpr sampler s(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    uint layer=tiles.get_array_size()-3;
    float2 uv=pixel/190.0;
    float4 a=tiles.sample(s,uv+float2(0.11,-0.24)*t,layer);
    float4 b=tiles.sample(s,uv.yx*0.73+float2(-0.17,0.08)*t,layer);
    float shimmer=saturate(dot(a.rgb+b.rgb,float3(0.22))+0.25*abs(a.a-b.a));
    float intensity=0.04+0.14*shimmer+0.24*edge*edge;
    return float4(mix(float3(0.10,0.22,0.31),float3(0.49,0.85,0.94),shimmer),intensity);
}

fragment float4 cloakArmourFragment(ArmourVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
                                   texture2d_array<float> tiles [[texture(1)]]) {
    if (f.options.z>0.5 && v.delta.z+f.eyeAspect.z<f.water.z) discard_fragment();
    float edge=1.0-abs(dot(normalize(v.normal),normalize(v.delta)));
    return cloakSurface(v.position.xy,f.options.x,edge,tiles);
}

fragment float4 cloakWeaponFragment(WeaponVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
                                   texture2d_array<float> tiles [[texture(0)]]) {
    return cloakSurface(v.position.xy,f.options.x,saturate(abs(v.light-0.65)),tiles);
}

fragment float4 armourFragment(ArmourVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
        texture2d_array<float> skin [[texture(0)]],texture2d_array<float> weapons [[texture(1)]],
        texture2d<float> marker [[texture(2)]]) {
    if (f.options.z>0.5 && v.delta.z+f.eyeAspect.z<f.water.z) discard_fragment();
    if (v.status.w>0.5) {
        constexpr sampler icon(coord::normalized,address::clamp_to_edge,filter::linear);
        if (marker.sample(icon,v.uv).a<0.5) discard_fragment();
        return float4(v.status.xyz,1);
    }
    // Dither the last second of a loose item's life in the opaque pass.
    if (v.status.y<0 && v.status.x<1 &&
        fract(52.982*fmod(dot(floor(v.position.xy),float2(0.06711,0.00584)),1.0))>v.status.x)
        discard_fragment();
    float3 accent=v.status.y<0.5 ? float3(0.02,0.85,1.0) :
                  v.status.y<1.5 ? float3(1.0,0.52,0.02) : float3(1.0,0.09,0.16);
    float3 rgb;
    {
        constexpr sampler tiled(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
        float3 n=normalize(v.normal);
        float rim=pow(1.0-saturate(dot(n,-normalize(v.delta))),4.0);
        float3 albedo=v.status.w < -0.5 ? weapons.sample(tiled,v.uv,uint(round(-v.status.w)-1.0)).rgb :
            skin.sample(tiled,v.uv,0).rgb;
        rgb=albedo*lighting(n,f)+accent*(0.14*rim);
    }
    if (v.status.y < -1.5) rgb*=0.38;
    // Negative flash denotes local shield absorption, positive a target hit.
    if (v.status.z<0) {
        float edge=1.0-abs(dot(normalize(v.normal),normalize(v.delta)));
        rgb+=float3(0.12,0.75,1.0)*(-v.status.z)*(0.3+edge*edge);
    } else rgb=mix(rgb,float3(1),0.83*v.status.z);
    return float4(haze(rgb,length(v.delta),f),1);
}

// Grenade DTS 18, lit and depth-tested at its authored scale.
vertex BuildingVertex missileVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        device const float4 *mesh [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant float4 *shots [[buffer(2)]]) {
    float3 v=shots[instance*2+1].xyz;
    float3 aim=length(v)>0.0001 ? normalize(v) : float3(0,1,0);
    float3 right=normalize(cross(aim,abs(aim.z)<0.99 ? float3(0,0,1) : float3(0,1,0)));
    float3x3 basis=float3x3(right,aim,cross(right,aim));
    float4 p=mesh[id*3];
    float3 d=shots[instance*2].xyz-f.eyeAspect.xyz+basis*p.xyz;
    return {projectWorld(d,f),mesh[id*3+1].xy,lighting(basis*mesh[id*3+2].xyz,f),d,uint(p.w),0.0,float2(0),0};
}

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
    return {projectWorld(d,f),float2(p.w,n.w),lighting(boneRotate(q,n.xyz),f),d,0u,0.0,float2(0),0};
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
    float surfaceFade;
    float4 position [[position]];
    float2 uv;
    float4 color;
};

vertex SmokeVertex smokeVertex(uint id [[vertex_id]], uint instance [[instance_id]],
        constant Frame &f [[buffer(1)]],constant float4 *particles [[buffer(2)]],
        constant float &fadeScale [[buffer(3)]]) {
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
    color.a*=smoothstep(1.5*fadeScale,5.0*fadeScale,clip.w);
    color.rgb=haze(pow(color.rgb,float3(2.2)),length(d),f);
    // Feather player mist where the camera-facing quad intersects the water.
    float height=puff.z+offset.y*f.up.z-waterHeight(puff.xy,f);
    float surfaceFade=fadeScale<1.0 ? height/max(0.01,0.2*puff.w) : 1.0;
    return {surfaceFade,clip,0.5+p*float2(0.5,-0.5),color};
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

fragment float4 dropletFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]], constant uint &layer [[buffer(2)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    return float4(tiles.sample(s,v.uv,layer).rgb*v.color.rgb*v.color.a,0);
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
    return {1.0,projectWorld(d,f),float2(u*shape.y,1.0-corner.y),color};
}

fragment float4 splashFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    return float4(tiles.sample(s,v.uv,7u).rgb*v.color.rgb*v.color.a,0);
}

fragment float4 smokeFragment(SmokeVertex v [[stage_in]], texture2d_array<float> tiles [[texture(0)]],
                              constant uint &layer [[buffer(2)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float alpha=tiles.sample(s,v.uv,layer).a*v.color.a*smoothstep(0.0,1.0,v.surfaceFade);
    return float4(v.color.rgb,alpha);
}

// The shockwave follows the same diagonal split as terrainVertex.
float waveGround(device const float *h, float2 grid) {
    float2 g=fract(grid/256.0)*256.0;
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
    uint geometry;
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
    uint surface=6*w.segments*w.rows;
    bool bottom=id>=surface;
    id%=surface;
    float4 impact=impacts[instance];
    float2 center=(impact.xy-f.originSpacing.xy)/f.originSpacing.w;
    float ground=f.originSpacing.z+waveGround(h,center);
    bool submerged=impact.z<waterHeight(impact.xy,f);
    // Only the underwater wave can originate below the river surface.
    center=fract(center/256.0)*256.0;
    if (submerged!=(w.underwater!=0) ||
        (w.geometry==0 && (abs(ground-impact.z)>0.1 || holes[uint(center.y)*256+uint(center.x)])))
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
    float z=w.geometry==2 ? impact.z+(bottom ? -1.0 : 1.0)*w.height*ridge :
            w.geometry==1 ? impact.z+0.04 : f.originSpacing.z+waveGround(h,grid)+0.04+w.height*ridge;
    float4 color=t<w.middle ? mix(w.colors[0],w.colors[1],t/w.middle)
                           : mix(w.colors[1],w.colors[2],(t-w.middle)/(1.0-w.middle));
    float3 delta=float3(xy,z)-f.eyeAspect.xyz;
    color.a*=1.0-smoothstep(f.fog.w,f.direction.w,length(delta));
    return {projectWorld(delta,f),uv*float2(w.wrap,1),w.geometry!=0 ? float2(-2) : grid,color};
}

fragment float4 waveFragment(WaveVertex v [[stage_in]],
        texture2d_array<float> tiles [[texture(0)]], device const uchar *holes [[buffer(0)]]) {
    uint2 cell=uint2(int2(floor(v.grid)))&255u;
    if (!all(v.grid==float2(-2)) && holes[cell.y*256+cell.x])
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

struct RainVertex {
    float4 position [[position]];
    float2 uv;
    float4 color;
};

float rainRandom(uint seed) {
    seed ^= seed >> 16;
    seed *= 0x7feb352du;
    seed ^= seed >> 15;
    seed *= 0x846ca68bu;
    seed ^= seed >> 16;
    return float(seed)*(1.0/4294967296.0);
}

struct RainDrop {
    float3 delta, velocity;
    float fade;
};

RainDrop rainDrop(uint index, constant Frame &f, constant float4 *params) {
    float4 shape=params[1], speeds=params[2], boxes=params[3];
    uint seed=5*index+1;
    bool nearBox=rainRandom(seed)<1.0-boxes.z;
    float radius=shape.z*(nearBox ? boxes.x : 1.0);
    float3 span=2.0*float3(radius,radius,radius/boxes.y);
    float3 phase=float3(rainRandom(seed+1),rainRandom(seed+2),rainRandom(seed+3));
    float speed=mix(speeds.x,speeds.y,rainRandom(seed+4));
    if (boxes.w==0) speed*=(nearBox ? speeds.w : speeds.z)/speeds.y;
    float3 velocity=float3(f.wind.xy*shape.w,-speed);
    // Wrap world-space trajectories around the eye without rotating them with the view.
    float3 d=(fract(phase+(velocity*f.options.x-f.eyeAspect.xyz)/span)-0.5)*span;
    float dist=length(d);
    float fade=smoothstep(0.8,3.0,dist)*(1.0-smoothstep(radius*0.7,radius,dist));
    fade*=1.0-smoothstep(0.42,0.5,abs(d.z/span.z));
    return {d,velocity,fade};
}

struct RainSurface {
    float height;
    bool water;
};

RainSurface rainSurface(float2 xy, constant Frame &f, device const float *roofs,
                        device const float *heights, device const uchar *holes) {
    float2 grid=(xy-f.originSpacing.xy)/f.originSpacing.w;
    uint2 cell=uint2(int2(floor(grid)))&255u;
    float land=holes[cell.y*256+cell.x] ? -INFINITY : waveGround(heights,grid)+f.originSpacing.z;
    int2 roof=int2(floor(xy+1024.0));
    if (all(roof>=0) && all(roof<2048)) land=max(land,roofs[roof.y*2048+roof.x]);
    float surface=waterHeight(xy,f);
    if (surface>land) return {surface,true};
    return {land,false};
}

vertex RainVertex rainVertex(uint id [[vertex_id]], uint index [[instance_id]],
        constant Frame &f [[buffer(1)]], constant float4 *params [[buffer(2)]],
        device const float *roofs [[buffer(3)]], device const float *heights [[buffer(0)]],
        device const uchar *holes [[buffer(4)]]) {
    const float2 corners[]={float2(-1,-1),float2(1,-1),float2(-1,1),
                            float2(1,-1),float2(1,1),float2(-1,1)};
    RainDrop drop=rainDrop(index,f,params);
    float3 d=drop.delta, velocity=drop.velocity;
    float4 shape=params[1];
    float3 world=d+f.eyeAspect.xyz;
    float fade=world.z>rainSurface(world.xy,f,roofs,heights,holes).height ? drop.fade : 0.0;
    float3 down=normalize(velocity);
    float3 side=cross(down,d);
    side=dot(side,side)>1e-6 ? normalize(side) : f.right.xyz;
    float2 p=corners[id];
    float3 point=d+0.5*(p.x*shape.x*side+p.y*shape.y*down);
    if (params[3].w==1) {
        float angle=6.2831853*rainRandom(index+31u);
        float2 r=float2(cos(angle),sin(angle));
        float2 xy=p.x*r+p.y*float2(-r.y,r.x);
        point=d+0.5*(xy.x*shape.x*f.right.xyz+xy.y*shape.y*f.up.xyz);
    }
    // Both precipitation sheets contain four rows of four tiles.
    float2 tile=float2(index&3u,(index>>2)&3u);
    float2 uv=(tile+0.5+0.48*p)*0.25;
    return {projectWorld(point,f),uv,float4(pow(params[0].rgb,float3(2.2)),params[0].a*fade)};
}

fragment float4 rainFragment(RainVertex v [[stage_in]], texture2d_array<float> drops [[texture(0)]]) {
    constexpr sampler s(coord::normalized,address::clamp_to_edge,filter::linear,mip_filter::linear);
    float alpha=drops.sample(s,v.uv,0u).a*v.color.a;
    return float4(v.color.rgb,alpha);
}

struct RainHit {
    float4 position [[position]];
    float2 uv;
    float4 color;
    float age [[flat]];
    uint water [[flat]];
    float2 river;
};

vertex RainHit rainHitVertex(uint id [[vertex_id]], uint index [[instance_id]],
        device const float *heights [[buffer(0)]], constant Frame &f [[buffer(1)]],
        constant float4 *params [[buffer(2)]], device const float *roofs [[buffer(3)]],
        device const uchar *holes [[buffer(4)]]) {
    const float2 corners[]={float2(-1,-1),float2(1,-1),float2(-1,1),
                            float2(1,-1),float2(1,1),float2(-1,1)};
    const RainHit hidden={float4(0,0,-1,1),float2(0),float4(0),0,0,float2(0)};
    RainDrop drop=rainDrop(index,f,params);
    float3 world=f.eyeAspect.xyz+drop.delta;
    // Trace the same falling streak backwards, correcting for wind on slopes.
    // No history buffer is needed. The contact stays fixed as the eye moves.
    RainSurface surface=rainSurface(world.xy,f,roofs,heights,holes);
    float age=(world.z-surface.height)/drop.velocity.z;
    if (age < -0.05 || age>0.8) return hidden;
    float2 xy=world.xy-drop.velocity.xy*age;
    RainSurface hit=rainSurface(xy,f,roofs,heights,holes);
    float life=hit.water ? 0.72 : 0.18;
    age=(world.z-hit.height)/drop.velocity.z;
    if (age<0 || age>=life || (hit.water && f.eyeAspect.z<hit.height)) return hidden;
    float3 center=float3(world.xy-drop.velocity.xy*age,hit.height)-f.eyeAspect.xyz;
    float dist=length(center);
    float t=age/life;
    float range=hit.water ? 24.0 : 14.0;
    float fade=smoothstep(0.3,1.0,dist)*(1.0-smoothstep(0.6*range,range,dist));
    if (fade<=0) return hidden;
    float2 p=corners[id];
    float3 offset;
    if (hit.water) {
        float radius=params[1].x*(0.16+1.65*t*(2.0-t));
        offset=float3(p*radius,0.004);
    } else {
        // A short fan of droplets above a dry impact.
        offset=params[1].x*(p.x*f.right.xyz+float3(0,0,(p.y+1.0)*0.43));
    }
    float opacity=fade*params[0].a*(1.0-t);
    float2 river=center.xy+offset.xy+f.eyeAspect.xy;
    return {projectWorld(center+offset,f),p,float4(params[0].rgb,opacity),t,uint(hit.water),river};
}

fragment float4 rainHitFragment(RainHit v [[stage_in]], constant Frame &f [[buffer(1)]]) {
    float alpha;
    float3 color=v.color.rgb;
    if (v.water) {
        float r=length(v.uv);
        float width=max(0.055,fwidth(r));
        if (!isfinite(waterHeight(v.river,f))) discard_fragment();
        // Pair a bright crest with a darker trough. The secondary crest
        // follows after the initial impact and fades into the river.
        float crest=1.0-smoothstep(0.0,width,abs(r-0.84));
        float trough=1.0-smoothstep(0.0,width,abs(r-0.75));
        float inner=1.0-smoothstep(0.0,width,abs(r-0.56));
        float wave=crest-0.7*trough+0.45*inner*smoothstep(0.1,0.35,v.age);
        color*=wave<0.0 ? 0.04 : 0.85;
        alpha=abs(wave)*min(0.42,0.029/width);
    } else {
        float t=v.age;
        float h=4.0*t*(1.0-t);
        float2 p=v.uv+float2(0,1);
        float d=min(length(p-float2(-0.83*t,1.15*h)),length(p-float2(0.7*t,0.85*h)));
        d=min(d,length(p-float2(0.18*t,1.7*h)));
        float width=max(0.17,0.75*fwidth(v.uv.x));
        alpha=0.45*(1.0-smoothstep(0.03,width,d))*0.17/width;
    }
    return float4(color,v.color.a*alpha);
}

// Each nozzle emits a scrolling plume (if defined) and short-lived particles.
// Reconstruct recent particle positions using the player's current velocity.
struct JetDraw {
    float4 originCount, axisTime, velocityRelease, timingSizes, spray;
    float4 initialColor, finalColor, shape, cool, hot, power;
};
struct JetVertex {
    float4 position [[position]];
    float3 world;
    float2 uv;
    float4 color;
    uint particle [[flat]];
};

vertex JetVertex jetVertex(uint id [[vertex_id]], uint instance [[instance_id]],
                           constant Frame &f [[buffer(1)]], constant JetDraw &j [[buffer(2)]]) {
    const float2 corners[]={float2(-1,-1),float2(1,-1),float2(-1,1),
                            float2(-1,1),float2(1,-1),float2(1,1)};
    float2 p=corners[id], uv=p*0.5+0.5;
    float3 pos=j.originCount.xyz, axis=j.axisTime.xyz;
    float3 side=cross(axis,f.forward.xyz);
    side=length_squared(side)>0.001 ? normalize(side) : f.right.xyz;
    float4 color;
    if (instance==0) {
        float t=uv.y, heat=j.power.x;
        pos.xy+=j.power.yz;
        pos+=axis*(j.shape.x*t*heat)+side*(p.x*j.shape.y*(1.0-0.65*t));
        uv=float2(t*j.shape.w+j.axisTime.w*j.shape.z,uv.x);
        color=mix(j.hot,j.cool,t)*heat;
        color.a*=1.0-t;
    } else {
        float period=j.timingSizes.x;
        float tick=j.axisTime.w/period;
        float age=(fract(tick)+float(instance-1))*period;
        float t=saturate(age/j.timingSizes.y);
        float seed=floor(tick)-float(instance)+j.power.w*103.0;
        float3 r=fract(sin(seed*float3(36.12,71.31,17.21))*4375.23);
        float phi=r.x*6.2831853;
        float angle=r.y*j.spray.z;
        float3 d=axis*cos(angle)+(side*cos(phi)+cross(axis,side)*sin(phi))*sin(angle);
        pos+=age*(d*(j.spray.x+j.spray.y*(r.z*2.0-1.0))-j.velocityRelease.xyz*(1.0-j.spray.w));
        pos+=(p.x*f.right.xyz+p.y*f.up.xyz)*mix(j.timingSizes.z,j.timingSizes.w,t)*0.5;
        color=mix(j.initialColor,j.finalColor,t);
        if (age>j.axisTime.w || age<j.velocityRelease.w) color.a=0;
    }
    return {projectWorld(pos-f.eyeAspect.xyz,f),pos,uv,color,uint(instance!=0)};
}

fragment float4 jetFragment(JetVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
        texture2d_array<float> tiles [[texture(0)]],constant uint &wet [[buffer(2)]]) {
    if(inWater(v.world,f)!=(wet!=0)) discard_fragment();
    constexpr sampler s(coord::normalized,s_address::repeat,t_address::clamp_to_edge,filter::linear);
    float4 tex=tiles.sample(s,v.uv,tiles.get_array_size()-2+v.particle);
    float amount=v.particle!=0 ? tex.a*0.095 : tex.r*4.5;
    return float4(v.color.rgb*v.color.a*amount,0);
}

// Torque fields occupy the transformed unit cube, anchored at one corner.
struct FieldBox {
    float4 origin, xAxis, yAxis, zAxis, tint, unpowered, animation, mapping;
};
struct FieldVertex {
    float4 position [[position]];
    float3 delta;
    float2 uv;
    float4 tint;
    uint layer [[flat]];
};
vertex FieldVertex fieldVertex(uint id [[vertex_id]], constant FieldBox &b [[buffer(0)]],
                               constant Frame &f [[buffer(1)]]) {
    const float2 corners[]={float2(0,0),float2(1,0),float2(0,1),
                            float2(1,0),float2(1,1),float2(0,1)};
    float3x3 axes=float3x3(b.xAxis.xyz,b.yAxis.xyz,b.zAxis.xyz);
    uint axis=id/12, u=axis==0 ? 1 : 0, v=axis==2 ? 1 : 2;
    float side=float((id/6)%2);
    float2 st=corners[id%6];
    float3 eye=f.eyeAspect.xyz-b.origin.xyz;
    float3 local=(eye*axes)/float3(dot(axes[0],axes[0]),dot(axes[1],axes[1]),dot(axes[2],axes[2]));
    // Only shade the entry face. Inside the volume, show the exit face instead.
    bool inside=all(local>=0.0) && all(local<=1.0);
    bool visible=inside || (local[axis]-side)*(side-0.5)>0.0;
    float3 d=axes[axis]*side+axes[u]*st.x+axes[v]*st.y-eye;
    float2 uv=st*float2(length(axes[u]),length(axes[v]))*b.mapping.xy;
    uv.y+=f.options.x*b.animation.w*0.01;
    uint layer=uint(b.animation.x+fmod(floor(f.options.x*b.animation.z),b.animation.y));
    return {visible ? projectWorld(d,f) : float4(0,0,-1,1),d,uv,
            mix(b.unpowered,b.tint,b.mapping.z),layer};
}
fragment float4 fieldFragment(FieldVertex v [[stage_in]], constant Frame &f [[buffer(1)]],
                              texture2d_array<float> tiles [[texture(6)]]) {
    if (f.options.z>0.5 && v.delta.z+f.eyeAspect.z<f.water.z) discard_fragment();
    constexpr sampler repeatField(coord::normalized,address::repeat,filter::linear,mip_filter::linear);
    float3 color=tiles.sample(repeatField,v.uv,v.layer).rgb*pow(v.tint.rgb,float3(2.2));
    float visibility=1.0-smoothstep(f.fog.w,f.direction.w,length(v.delta));
    return float4(oceanHaze(color,v.delta,f),v.tint.a*visibility);
}

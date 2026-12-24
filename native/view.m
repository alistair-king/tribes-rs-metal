#import <Cocoa/Cocoa.h>
#import <MetalKit/MetalKit.h>
#import <simd/simd.h>

typedef struct {
    simd_float4 fog, direction, sun, ambient, cloudHeight, cloudX, cloudY, wind, water, extent, tile, oceanFog;
    simd_float4 pools[9][3];
} Environment;
_Static_assert(sizeof(Environment)==624, "Environment ABI");

static BOOL submergedPoint(const Environment *env, const float *point) {
    for (int i=0;i<10;i++) {
        simd_float4 water=i ? env->pools[i-1][0] : env->water;
        simd_float4 extent=i ? env->pools[i-1][1] : env->extent;
        if (!extent.x) break;
        if (point[2]<water.z && point[0]>=water.x && point[0]<=water.x+extent.x &&
            point[1]>=water.y && point[1]<=water.y+extent.y) return YES;
    }
    return NO;
}

typedef struct {
    simd_float4 originSpacing, eyeAspect, right, up, forward;
    Environment environment;
    simd_float4 options;
} Frame;

enum { NoPack, AmmoPack, EnergyPack, RepairPack, ShieldPack, CloakingPack, JammerPack, MotionPack, PulsePack, InventoryPack, SatchelPack, LandspikePack, SpiderClampPack, PackKinds, DropKinds=PackKinds+12 };
#import "player.h"
#import "loadout.h"
#import "voice.h"
typedef int (*PlayerUpdate)(void *, PlayerFrame *, double, float, float, float, unsigned, unsigned);
enum { Jump = 1, Jet = 2, Place = 4, Respawn = 8 };

typedef struct {
    const float *vertices;
    size_t count;
    const float *poses;
    size_t nodes, frames;
    const unsigned char *pixels;
    float duration, stride;
    float markerHead[2];
    size_t rootFrames, bodyCount, targetCount;
} ArmourBuffers;

typedef struct {
    float color[4], length, width, minPixels, crossSize, crossCos;
    uint32_t renderCross, alpha;
    float viewportHeight;
} Tracer;
_Static_assert(sizeof(Tracer)==48,"Tracer layout");

typedef struct {
    uint32_t segments, rows;
    float life, middle, velocity, acceleration, width, height, wrap, curve;
    uint32_t underwater;
    unsigned geometry;
    float colors[3][4];
} Wave;
_Static_assert(sizeof(Wave)==96, "Wave layout");

typedef struct {
    const float *grenade;
    size_t grenadeCount;
    const float *rotation;
    size_t keyCount;
    const unsigned char *grenadePixels;
    size_t layerCount;
    float spinDuration;
} ShellBuffers;

typedef struct {
    float pose[3][8], effects[40][8], cooldown, flash;
    unsigned sound, switchSound, switchEvent, nextShot, slot;
    float tracers[33][8], mortar[2], repair[3], gain[18], pan[18];
} ReplayWeapon;
typedef struct {
    float pose[5][4];
    const float *fx;
    size_t count;
    unsigned sound, unarmed;
} ReplayStation;
typedef struct { unsigned event; float gain, pan; } ReplayReport;
typedef struct { const unsigned char *bytes; size_t len; } ReplayMessage;
typedef struct { size_t previous; ReplayCall calls[8]; ReplayMessage messages[8]; ReplayReport shots[12], step, deploy[5]; } ReplayMix;
typedef unsigned (*ReplayAudio)(void *,const void *,double,float,float,PlayerFrame *,ReplayMix *);
typedef struct {
    unsigned relation;
    float motion[6];
    unsigned slot, armour, pack;
    float height;
    unsigned flags;
    unsigned repairID;
    float pitch, jetSeconds, velocity[3];
    struct { float bones[36][8]; unsigned count; } death;
    float launcher[3][8];
} ReplayActor;
typedef struct {
    unsigned image;
    float elevation, minimum, distance;
    uint8_t colors[2][4];
    BeaconStyle beacon;
} PlayerMarker;

typedef struct {
    const LoadoutInfo *loadouts;
    size_t loadoutCount;
    void *inventory;
    InventoryEvent inventoryEvent;
    const Asset *menuSounds;
    const float *vertices;
    size_t count, structures;
    const unsigned char *pixels;
    size_t layers;
    const unsigned char *lightmaps;
    size_t lightmapCount;
    const float *fields;
    size_t fieldCount;
    const unsigned char *fieldPixels;
    size_t fieldLayers;
    const float (*generators)[4];
    size_t generatorCount;
    const float *powerKeys;
    size_t powerKeyCount;
    const float *powerLights;
    size_t powerLightCount;
    const float *marks;
    size_t markCount;
    const uint8_t *stationLights;
    size_t stationLightCount;
    const uint32_t *stationPower;
    size_t stationPowerCount;
    float powerDuration;
    uint32_t alarmModes;
    const unsigned char *holes;
    const float *environment;
    const unsigned char *sky;
    size_t skyLayers;
    ArmourBuffers armour[3];
    const float *weapon;
    size_t weaponStarts[13];
    float repairParams[8];
    const unsigned char *weaponPixels;
    size_t weaponLayers;
    uint32_t repairPack[2], turretPacks[2][2], sensorModel[11][2];
    const float *loader;
    size_t loaderCount;
    const float *missileVertices;
    size_t missileCount, missileSplit[2];
    const unsigned char *missilePixels;
    size_t missileLayers;
    float missileRelease;
    ShellBuffers shells[2];
    float grenadeLife;
    const float *debrisVertices;
    size_t debrisVertexCount;
    const unsigned char *debrisPixels;
    size_t debrisLayers, debrisPieces;
    const float *casingVertices;
    size_t casingVertexCount;
    const unsigned char *casingPixels;
    Tracer tracer[12];
    const unsigned char *tracerPixels;
    Wave wavesByMedium[4];
    float startEye[3], startYaw;
    const float *replay;
    size_t replayCount;
    float replayStep, replayHeight;
    const void *recording;
    ReplayAudio replayAudio;
    unsigned (*actors)(void *,const void *,float,ReplayActor *,ReplayWeapon *,ReplayStation *,PlayerFrame *);
    unsigned startCTF, radioKey;
    const CounterFont *font;
    const unsigned char *atlas;
    size_t atlasLen;
    const Asset *assets;
    size_t assetCount, ambientCount, emitterCount;
    float waterEffect;
    PlayerMarker marker;
    unsigned indoorAudio, rainCount;
    float rainParams[4][4];
    const unsigned char *rainPixels;
    const float *roofs;
    void *simulation;
    PlayerUpdate update;
    void *radio;
    RadioInput radioInput;
} Buildings;

// Let drag gestures pass through landmark labels.
@interface MapLabel : NSTextField
@end
@implementation MapLabel
- (NSView *)hitTest:(NSPoint)point { return nil; }
@end

@interface Landscape : MTKView <NSWindowDelegate> {
    id<MTLCommandQueue> queue;
    id<MTLRenderPipelineState> pipeline, buildingPipeline, practicePipeline, armourPipeline, dropPipeline;
    id<MTLRenderPipelineState> cloakedArmour, cloakedWeapon;
    const uint32_t *packModel[PackKinds];
    simd_float4 dropPivot[DropKinds];
    NSRange dropRange[DropKinds];
    id<MTLBuffer> armourVertices[3], armourPoses[3];
    id<MTLTexture> armourTextures[3];
    NSUInteger armourCounts[3], bodyCounts[3];
    uint32_t repairPack[2], turretPacks[2][2], sensorModel[11][2];
    simd_float4 armourClips[3], runClips[3];
    simd_float2 markerHeads[3];
    BOOL showHitboxes;
    id<MTLBuffer> buildings, holes, powerKeys, powerLights, marks, stationPower;
    id<MTLRenderPipelineState> powerPipeline, markPipeline, stationPipeline;
    NSUInteger powerLightCount, markCount;
    NSData *stationLights;
    float powerDuration, powerStart[8];
    id<MTLTexture> buildingTiles, lightmaps, skyTiles, rainTexture;
    id<MTLBuffer> roofs;
    id<MTLRenderPipelineState> rainPipeline, rainHitPipeline;
    simd_float4 rainParams[4];
    unsigned rainCount;
    id<MTLRenderPipelineState> fieldPipeline;
    id<MTLTexture> fieldTiles;
    NSMutableData *fieldBoxes;
    float fieldClock;
    id<MTLRenderPipelineState> skyPipeline, waterPipeline;
    MTLRenderPassDescriptor *mirrorPass;
    BOOL overview;
    double startTime;
    const float *replay;
    size_t replayCount;
    double replayTime, replayEnd;
    float replayStep, replayHeight;
    const void *recording;
    ReplayAudio replayAudio;
    unsigned (*actors)(void *,const void *,float,ReplayActor *,ReplayWeapon *,ReplayStation *,PlayerFrame *);
    BOOL replayPaused, replaySilent;
    NSString *replayTitle;
    int replaySecond;
    unsigned nextShot, shotSound, switchEvent, remoteReport[12];
    double lastReplayTick;
    NSUInteger vertexCount, structureCount;
    simd_float4 generators[8];
    NSUInteger generatorCount;
    simd_uint2 power; // disabled generator bits, scripted alarm modes by active count
    BOOL hideBuildings, hideLightmaps, hidePlants;
    id<MTLDepthStencilState> depth;
    id<MTLBuffer> samples, weights;
    id<MTLTexture> tiles;
    NSData *points;
    NSMutableArray<MapLabel *> *labels;
    BOOL showLabels;
    Frame frame;
    simd_float3 eye, startEye;
    float yaw, pitch, startYaw;
    simd_float2 cameraLook;
    double previous;
    MapLabel *fpsLabel, *playerLabel;
    NSLayoutConstraint *noticeBottom;
    PlayerOverlay *overlay;
    RadioPanel *radio;
    LoadoutPanel *menu;
    PlayerFrame player;
    PlayerMarker marker;
    id<MTLTexture> markerTexture;
    unsigned replayRelation[12];
    BOOL firing, queuedFire;
    CGPoint cursorBeforeCapture;
    NSTimeInterval captureStarted;
    BOOL waitingForRelativeMotion;
    id<MTLBuffer> launcher, loader, grenadeMesh[2], grenadeSpin[2];
    id<MTLTexture> grenadeTiles[2], missileTiles;
    id<MTLBuffer> missileMesh;
    id<MTLRenderPipelineState> missilePipeline;
    size_t missileStarts[4];
    float missileRelease;
    id<MTLRenderPipelineState> grenadePipeline, smokePipeline, wavePipeline, crescentPipeline, bubblePipeline, dropletPipeline, splashPipeline, grenadeBurstPipeline, decalPipeline;
    Wave wavesByMedium[4];
    unsigned grenadeCount[2], spinKeys[2];
    float spinDuration[2], grenadeLife;
    size_t weaponStarts[13];
    float repairParams[8];
    Tracer tracer[12];
    id<MTLBuffer> debrisMesh;
    id<MTLTexture> debrisTiles;
    size_t debrisVertexCount, debrisPieces;
    id<MTLBuffer> casingMesh;
    id<MTLTexture> casingTiles;
    size_t casingVertexCount;
    id<MTLRenderPipelineState> tracerPipeline, casingPipeline;
    id<MTLTexture> weaponTiles, tracerTiles;
    id<MTLRenderPipelineState> launcherPipeline, effectPipeline, repairPipeline, jetPipeline;
    id<MTLDepthStencilState> effectDepth;
    void *simulation;
    PlayerUpdate updatePlayer;
    BOOL playing, thirdPerson, mouseJet, queuedJump, captured, directCTF, pairedCTF;
    CGFloat weaponScroll, resultScroll;
    int scrollRequest[3];
    unsigned clickRequest[3],chatAction;
    NSString *messageKey;
    double lastHUD, equippedAt;
    CFTimeInterval fpsStart;
    NSUInteger sampledFrames, timingGeneration;
    double gpuSeconds;
    NSTimer *benchmarkTimer, *pairedTimer;
    NSMutableSet<NSString *> *keys;
    BOOL fast;
}
- (BOOL)prepare:(const float *)heights weights:(const unsigned char *)blend
          tiles:(const unsigned char *)pixels tileCount:(size_t)tileCount origin:(const float *)origin
        spacing:(float)spacing mesh:(const Buildings *)mesh source:(NSString *)source;
@end

@implementation Landscape
- (id<MTLTexture>)textureArray:(const unsigned char *)pixels layers:(NSUInteger)layers edge:(NSUInteger)edge {
    return [self textureArray:pixels layers:layers edge:edge lightmap:NO];
}
- (id<MTLTexture>)textureArray:(const unsigned char *)pixels layers:(NSUInteger)layers
                          edge:(NSUInteger)edge lightmap:(BOOL)lightmap {
    MTLTextureDescriptor *desc = [MTLTextureDescriptor
        texture2DDescriptorWithPixelFormat:(lightmap ? MTLPixelFormatRGBA8Unorm : MTLPixelFormatRGBA8Unorm_sRGB)
        width:edge height:edge mipmapped:!lightmap];
    desc.textureType = MTLTextureType2DArray;
    desc.arrayLength = layers;
    desc.storageMode = MTLStorageModeShared;
    desc.usage = MTLTextureUsageShaderRead;
    id<MTLTexture> array = [self.device newTextureWithDescriptor:desc];
    if (!array) return nil;
    for (NSUInteger i = 0; i < layers; ++i) {
        [array replaceRegion:MTLRegionMake2D(0,0,edge,edge) mipmapLevel:0 slice:i
                   withBytes:pixels + i*edge*edge*4 bytesPerRow:edge*4 bytesPerImage:edge*edge*4];
    }
    return array;
}
- (void)resetCamera {
    eye = startEye;
    yaw = startYaw;
    pitch = -0.38;
}
- (BOOL)prepare:(const float *)heights weights:(const unsigned char *)blend
          tiles:(const unsigned char *)pixels tileCount:(size_t)tileCount origin:(const float *)origin
        spacing:(float)spacing mesh:(const Buildings *)mesh source:(NSString *)source {
    frame.originSpacing = (simd_float4){origin[0],origin[1],origin[2],spacing};
    memcpy(&frame.environment, mesh->environment, sizeof(Environment));
    overlay = [[PlayerOverlay alloc] initWithFrame:self.bounds];
    overlay.wantsLayer = YES;
    overlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    overlay.hidden = YES;
    [overlay loadCounter:mesh->font atlas:[NSData dataWithBytes:mesh->atlas length:mesh->atlasLen]];
    [overlay loadAssets:mesh->assets count:mesh->assetCount ambience:mesh->ambientCount sources:mesh->emitterCount generators:mesh->generatorCount effect:mesh->waterEffect indoors:mesh->indoorAudio];
    marker=mesh->marker;
    overlay.beaconStyle=marker.beacon;
    const Asset *icon=&mesh->assets[marker.image];
    markerTexture=[[[MTKTextureLoader alloc] initWithDevice:self.device]
        newTextureWithData:[NSData dataWithBytes:icon->bytes length:icon->len] options:nil error:nil];
    if (!markerTexture) return NO;
    [self addSubview:overlay];
    radio=[[RadioPanel alloc] initWithFrame:self.bounds];
    radio.autoresizingMask=NSViewWidthSizable|NSViewHeightSizable;
    radio.context=mesh->radio;
    radio.desktop=mesh->simulation;
    radio.openKey=mesh->radioKey;
    radio.input=mesh->radioInput;
    radio.hidden=YES;
    [self addSubview:radio];
    menu=[[LoadoutPanel alloc] initWithFrame:self.bounds];
    directCTF=mesh->startCTF!=0;
    overlay.practiceHints=!directCTF;
    pairedCTF=mesh->startCTF>=2;
    menu.items=mesh->loadouts;
    menu.screen=mesh->inventory;
    menu.input=mesh->inventoryEvent;
    [menu loadSounds:mesh->menuSounds];
    menu.bitmap=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:640 pixelsHigh:480
        bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
        bytesPerRow:2560 bitsPerPixel:32];
    if (!menu.bitmap) return NO;
    menu.autoresizingMask=NSViewWidthSizable|NSViewHeightSizable;
    menu.hidden=YES;
    [self addSubview:menu];
    simulation = mesh->simulation;
    updatePlayer = mesh->update;
    startTime = CACurrentMediaTime();
    replay=mesh->replay;
    replayCount=mesh->replayCount;
    replayStep=mesh->replayStep;
    replayHeight=mesh->replayHeight;
    recording=mesh->recording;
    replayAudio=mesh->replayAudio;
    actors=mesh->actors;
    if (replayCount) replayEnd=(replayCount-1)*(double)replayStep;
    replaySecond=-1;
    startYaw=mesh->startYaw;
    startEye=(simd_float3){mesh->startEye[0],mesh->startEye[1],mesh->startEye[2]};
    [self resetCamera];
    keys = [NSMutableSet set];
    self.depthStencilPixelFormat = MTLPixelFormatDepth32Float;
    self.colorPixelFormat = MTLPixelFormatBGRA8Unorm_sRGB;
    self.clearColor = MTLClearColorMake(0.56,0.76,0.9,1);
    queue = [self.device newCommandQueue];
    samples = [self.device newBufferWithBytes:heights length:65536*sizeof(float)
                                      options:MTLResourceStorageModeShared];
    weights = [self.device newBufferWithBytes:blend length:65536*8
                                     options:MTLResourceStorageModeShared];
    vertexCount = mesh->count;
    structureCount = mesh->structures;
    if (mesh->generatorCount > 8) return NO;
    stationLights = [NSData dataWithBytes:mesh->stationLights length:mesh->stationLightCount];
    if (mesh->stationPowerCount) {
        stationPower = [self.device newBufferWithBytes:mesh->stationPower length:mesh->stationPowerCount*8*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        if (!stationPower) return NO;
    }
    generatorCount = mesh->generatorCount;
    powerLightCount = mesh->powerLightCount;
    if (powerLightCount) {
        powerLights = [self.device newBufferWithBytes:mesh->powerLights length:powerLightCount*12*sizeof(float) options:MTLResourceStorageModeShared];
        if (!powerLights) return NO;
    }
    if (generatorCount) {
        powerDuration = mesh->powerDuration;
        if (!powerLightCount || !mesh->powerKeyCount || !(powerDuration>0)) return NO;
        powerKeys = [self.device newBufferWithBytes:mesh->powerKeys length:mesh->powerKeyCount*8*sizeof(float) options:MTLResourceStorageModeShared];
        if (!powerKeys || !powerLights) return NO;
    }
    markCount = mesh->markCount;
    if (markCount) {
        marks = [self.device newBufferWithBytes:mesh->marks length:markCount*12*sizeof(float) options:MTLResourceStorageModeShared];
        if (!marks) return NO;
    }
    if (generatorCount) memcpy(generators, mesh->generators, generatorCount*sizeof(simd_float4));
    power = (simd_uint2){0,mesh->alarmModes};
    buildings = [self.device newBufferWithBytes:mesh->vertices length:vertexCount*12*sizeof(float)
                                        options:MTLResourceStorageModeShared];
    holes = [self.device newBufferWithBytes:mesh->holes length:65536 options:MTLResourceStorageModeShared];
    memcpy(repairParams,mesh->repairParams,sizeof(repairParams));
    memcpy(weaponStarts, mesh->weaponStarts, sizeof(weaponStarts));
    launcher = [self.device newBufferWithBytes:mesh->weapon length:weaponStarts[12]*12*sizeof(float) options:MTLResourceStorageModeShared];
    loader=[self.device newBufferWithBytes:mesh->loader length:mesh->loaderCount*8*sizeof(float) options:MTLResourceStorageModeShared];
    debrisVertexCount=mesh->debrisVertexCount;
    debrisPieces=mesh->debrisPieces;
    if (!debrisPieces || debrisPieces>32) return NO;
    debrisMesh=[self.device newBufferWithBytes:mesh->debrisVertices length:debrisVertexCount*12*sizeof(float) options:MTLResourceStorageModeShared];
    debrisTiles=[self textureArray:mesh->debrisPixels layers:mesh->debrisLayers edge:256];
    if (!debrisMesh || !debrisTiles) return NO;
    casingVertexCount=mesh->casingVertexCount;
    casingMesh=[self.device newBufferWithBytes:mesh->casingVertices length:casingVertexCount*12*sizeof(float) options:MTLResourceStorageModeShared];
    casingTiles=[self textureArray:mesh->casingPixels layers:1 edge:256];
    if (!casingMesh || !casingTiles) return NO;
    memcpy(tracer,mesh->tracer,sizeof(tracer));
    tracerTiles=[self textureArray:mesh->tracerPixels layers:19 edge:256];
    if (!tracerTiles) return NO;
    memcpy(sensorModel,mesh->sensorModel,sizeof(sensorModel));
    memcpy(repairPack,mesh->repairPack,sizeof(repairPack));
    weaponTiles = [self textureArray:mesh->weaponPixels layers:mesh->weaponLayers edge:256];
    if (!launcher || !loader || !weaponTiles) return NO;
    missileMesh=[self.device newBufferWithBytes:mesh->missileVertices length:mesh->missileCount*12*sizeof(float) options:MTLResourceStorageModeShared];
    missileTiles=[self textureArray:mesh->missilePixels layers:mesh->missileLayers edge:256];
    if (!missileMesh || !missileTiles) return NO;
    missileStarts[1]=mesh->missileSplit[0];
    missileStarts[2]=mesh->missileSplit[1];
    missileStarts[3]=mesh->missileCount;
    missileRelease=mesh->missileRelease;
    grenadeLife=mesh->grenadeLife;
    memcpy(wavesByMedium,mesh->wavesByMedium,sizeof(wavesByMedium));
    for (int k=0;k<2;k++) {
        const ShellBuffers *shell=&mesh->shells[k];
        grenadeCount[k]=(unsigned)shell->grenadeCount;
        spinKeys[k]=(unsigned)shell->keyCount;
        spinDuration[k]=shell->spinDuration;
        grenadeMesh[k]=[self.device newBufferWithBytes:shell->grenade length:grenadeCount[k]*8*sizeof(float) options:MTLResourceStorageModeShared];
        grenadeSpin[k]=[self.device newBufferWithBytes:shell->rotation length:spinKeys[k]*4*sizeof(float) options:MTLResourceStorageModeShared];
        grenadeTiles[k]=[self textureArray:shell->grenadePixels layers:shell->layerCount edge:256];
        if (!grenadeMesh[k] || !grenadeSpin[k] || !grenadeTiles[k]) return NO;
    }
    if (tileCount<2 || tileCount>9) return NO;
    tiles = [self textureArray:pixels layers:tileCount edge:256];
    buildingTiles = [self textureArray:mesh->pixels layers:mesh->layers edge:256];
    lightmaps = mesh->lightmapCount ?
        [self textureArray:mesh->lightmaps layers:mesh->lightmapCount edge:256 lightmap:YES] : buildingTiles;
    if (!lightmaps) return NO;
    skyTiles = [self textureArray:mesh->sky layers:mesh->skyLayers edge:512];
    if (!skyTiles || !tiles || !buildingTiles || !buildings || !holes || !queue) return NO;
    id<MTLCommandBuffer> upload = [queue commandBuffer];
    id<MTLBlitCommandEncoder> blit = [upload blitCommandEncoder];
    for (unsigned i=0; i<3; ++i) {
        ArmourBuffers a = mesh->armour[i];
        armourVertices[i] = [self.device newBufferWithBytes:a.vertices length:a.count*12*sizeof(float) options:MTLResourceStorageModeShared];
        armourPoses[i] = [self.device newBufferWithBytes:a.poses length:a.nodes*a.frames*8*sizeof(float) options:MTLResourceStorageModeShared];
        armourTextures[i] = [self textureArray:a.pixels layers:1 edge:256];
        if (!armourVertices[i] || !armourPoses[i] || !armourTextures[i]) return NO;
        markerHeads[i]=(simd_float2){a.markerHead[0],a.markerHead[1]};
        armourCounts[i] = a.targetCount;
        bodyCounts[i] = a.bodyCount;
        armourClips[i] = (simd_float4){(float)a.nodes,(float)a.rootFrames,a.duration,-1};
        runClips[i] = (simd_float4){(float)a.nodes,(float)(a.frames-a.rootFrames),a.stride,0};
        [blit generateMipmapsForTexture:armourTextures[i]];
    }
    // Reuse the first rig's pack vertices, anchored at the base of the mesh.
    for (size_t i=0; i<mesh->loadoutCount; i++) {
        unsigned kind=menu.items[i].packKind;
        if (kind) packModel[kind]=menu.items[i].pack;
    }
    packModel[RepairPack]=repairPack;
    memcpy(turretPacks,mesh->turretPacks,sizeof(turretPacks));
    packModel[LandspikePack]=turretPacks[0];
    packModel[SpiderClampPack]=turretPacks[1];
    for (unsigned kind=1;kind<DropKinds;kind++) {
        NSUInteger dropStart, dropCount;
        if (kind<PackKinds) {
            if (!packModel[kind]) continue;
            dropStart=armourCounts[0]+weaponStarts[12]+packModel[kind][0];
            dropCount=packModel[kind][1];
        } else {
            unsigned slot=kind-PackKinds;
            dropStart=armourCounts[0]+weaponStarts[slot];
            dropCount=weaponStarts[slot+1]-weaponStarts[slot];
        }
        if (!dropCount || dropStart+dropCount>mesh->armour[0].count) return NO;
        dropRange[kind]=NSMakeRange(dropStart,dropCount);
        simd_float3 lo=simd_make_float3(INFINITY,INFINITY,INFINITY), hi=-lo;
        for (NSUInteger j=dropStart; j<dropStart+dropCount; j++) {
            const float *v=mesh->armour[0].vertices+12*j;
            simd_float3 pos={v[0],v[1],v[2]};
            lo=simd_min(lo,pos);
            hi=simd_max(hi,pos);
        }
        dropPivot[kind]=(simd_float4){(lo.x+hi.x)/2,(lo.y+hi.y)/2,lo.z,0};
    }
    [blit generateMipmapsForTexture:debrisTiles];
    [blit generateMipmapsForTexture:casingTiles];
    [blit generateMipmapsForTexture:tracerTiles];
    [blit generateMipmapsForTexture:weaponTiles];
    [blit generateMipmapsForTexture:missileTiles];
    for (int k=0;k<2;k++) [blit generateMipmapsForTexture:grenadeTiles[k]];
    [blit generateMipmapsForTexture:skyTiles];
    if (mesh->fieldCount) {
        fieldBoxes=[NSMutableData dataWithBytes:mesh->fields length:mesh->fieldCount*8*sizeof(simd_float4)];
        fieldClock=-1;
        fieldTiles=[self textureArray:mesh->fieldPixels layers:mesh->fieldLayers edge:256];
        if (!fieldTiles || !fieldBoxes) { [blit endEncoding]; return NO; }
        [blit generateMipmapsForTexture:fieldTiles];
    }
    rainCount=mesh->rainCount;
    if (rainCount) {
        memcpy(rainParams,mesh->rainParams,sizeof(rainParams));
        rainTexture=[self textureArray:mesh->rainPixels layers:1 edge:256];
        roofs=[self.device newBufferWithBytes:mesh->roofs length:2048*2048*sizeof(float) options:MTLResourceStorageModeShared];
        if (!rainTexture || !roofs) { [blit endEncoding]; return NO; }
        [blit generateMipmapsForTexture:rainTexture];
    }
    [blit generateMipmapsForTexture:tiles];
    [blit generateMipmapsForTexture:buildingTiles];
    [blit endEncoding];
    [upload commit];
    [upload waitUntilCompleted];
    if (upload.status != MTLCommandBufferStatusCompleted) {
        NSLog(@"Terrain mipmap generation failed %@", upload.error);
        return NO;
    }
    NSError *error = nil;
    id<MTLLibrary> lib = [self.device newLibraryWithSource:source options:nil error:&error];
    if (!lib) { NSLog(@"Shader compilation failed %@", error); return NO; }
    MTLRenderPipelineDescriptor *p = [MTLRenderPipelineDescriptor new];
    p.vertexFunction = [lib newFunctionWithName:@"terrainVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"terrainFragment"];
    p.colorAttachments[0].pixelFormat = self.colorPixelFormat;
    p.depthAttachmentPixelFormat = self.depthStencilPixelFormat;
    pipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!pipeline) { NSLog(@"Pipeline creation failed %@", error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"buildingVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"buildingFragment"];
    buildingPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!buildingPipeline) { NSLog(@"Building pipeline failed %@", error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"missileVertex"];
    missilePipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!missilePipeline) { NSLog(@"Missile pipeline failed %@",error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"grenadeVertex"];
    grenadePipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!grenadePipeline) { NSLog(@"Grenade pipeline failed %@",error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"practiceVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"practiceFragment"];
    practicePipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!practicePipeline) { NSLog(@"Practice pipeline failed %@", error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"armourVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"armourFragment"];
    armourPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!armourPipeline) { NSLog(@"Armour pipeline failed %@", error); return NO; }
    p.colorAttachments[0].blendingEnabled=YES;
    p.colorAttachments[0].sourceRGBBlendFactor=MTLBlendFactorSourceAlpha;
    p.colorAttachments[0].destinationRGBBlendFactor=MTLBlendFactorOneMinusSourceAlpha;
    p.colorAttachments[0].destinationAlphaBlendFactor=MTLBlendFactorOneMinusSourceAlpha;
    p.fragmentFunction=[lib newFunctionWithName:@"cloakArmourFragment"];
    cloakedArmour=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    p.vertexFunction=[lib newFunctionWithName:@"launcherVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"cloakWeaponFragment"];
    cloakedWeapon=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!cloakedArmour || !cloakedWeapon) { NSLog(@"Cloak pipeline failed %@",error); return NO; }
    p.colorAttachments[0].blendingEnabled=NO;
    p.fragmentFunction=[lib newFunctionWithName:@"armourFragment"];
    p.vertexFunction = [lib newFunctionWithName:@"dropVertex"];
    dropPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!dropPipeline) { NSLog(@"Pack pipeline failed %@",error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"skyVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"skyFragment"];
    skyPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!skyPipeline) { NSLog(@"Sky pipeline failed %@", error); return NO; }
    if (fieldTiles) {
        p.vertexFunction=[lib newFunctionWithName:@"fieldVertex"];
        p.fragmentFunction=[lib newFunctionWithName:@"fieldFragment"];
        p.colorAttachments[0].blendingEnabled=YES;
        p.colorAttachments[0].sourceRGBBlendFactor=MTLBlendFactorSourceAlpha;
        p.colorAttachments[0].destinationRGBBlendFactor=MTLBlendFactorOneMinusSourceAlpha;
        p.colorAttachments[0].destinationAlphaBlendFactor=MTLBlendFactorOneMinusSourceAlpha;
        fieldPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!fieldPipeline) { NSLog(@"Force field pipeline failed %@",error); return NO; }
    }
    if (frame.environment.water.w > 0) {
        p.vertexFunction = [lib newFunctionWithName:@"waterVertex"];
        p.fragmentFunction = [lib newFunctionWithName:@"waterFragment"];
        p.colorAttachments[0].blendingEnabled = YES;
        p.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
        p.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        p.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        waterPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!waterPipeline) { NSLog(@"Water pipeline failed %@", error); return NO; }
    }
    p.colorAttachments[0].blendingEnabled = NO;
    p.vertexFunction = [lib newFunctionWithName:@"launcherVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"launcherFragment"];
    launcherPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!launcherPipeline) { NSLog(@"Launcher pipeline failed %@",error); return NO; }
    p.colorAttachments[0].blendingEnabled = YES;
    p.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorOne;
    p.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOne;
    p.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorZero;
    p.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOne;
    p.vertexFunction = [lib newFunctionWithName:@"buildingVertex"];
    p.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    p.fragmentFunction = [lib newFunctionWithName:@"markFragment"];
    markPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!markPipeline) { NSLog(@"Generator decal pipeline failed %@",error); return NO; }
    p.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOne;
    p.fragmentFunction = [lib newFunctionWithName:@"powerFragment"];
    powerPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!powerPipeline) { NSLog(@"Generator pipeline failed %@",error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"stationVertex"];
    stationPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!stationPipeline) { NSLog(@"Station pipeline failed %@",error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"jetVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"jetFragment"];
    jetPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!jetPipeline) { NSLog(@"Jet pipeline failed %@",error); return NO; }
    p.vertexFunction = [lib newFunctionWithName:@"effectVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"effectFragment"];
    effectPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!effectPipeline) { NSLog(@"Effect pipeline failed %@",error); return NO; }
    p.vertexFunction=[lib newFunctionWithName:@"repairVertex"];
    repairPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!repairPipeline) { NSLog(@"Repair pipeline failed %@",error); return NO; }
    p.vertexFunction=[lib newFunctionWithName:@"tracerVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"tracerFragment"];
    p.colorAttachments[0].destinationRGBBlendFactor=tracer[0].alpha ? MTLBlendFactorOneMinusSourceAlpha : MTLBlendFactorOne;
    tracerPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!tracerPipeline) { NSLog(@"Tracer pipeline failed %@",error); return NO; }
    p.colorAttachments[0].destinationRGBBlendFactor=MTLBlendFactorOne;
    p.vertexFunction=[lib newFunctionWithName:@"waveVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"waveFragment"];
    wavePipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!wavePipeline) { NSLog(@"Shockwave pipeline failed %@",error); return NO; }
    p.vertexFunction=[lib newFunctionWithName:@"smokeVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"crescentFragment"];
    crescentPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!crescentPipeline) { NSLog(@"Crescent pipeline failed %@",error); return NO; }
    p.fragmentFunction=[lib newFunctionWithName:@"grenadeBurstFragment"];
    grenadeBurstPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!grenadeBurstPipeline) { NSLog(@"Grenade burst pipeline failed %@",error); return NO; }
    p.fragmentFunction=[lib newFunctionWithName:@"bubbleFragment"];
    bubblePipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!bubblePipeline) { NSLog(@"Bubble pipeline failed %@",error); return NO; }
    p.fragmentFunction=[lib newFunctionWithName:@"dropletFragment"];
    dropletPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!dropletPipeline) { NSLog(@"Droplet pipeline failed %@",error); return NO; }
    p.vertexFunction=[lib newFunctionWithName:@"splashVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"splashFragment"];
    splashPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!splashPipeline) { NSLog(@"Splash pipeline failed %@",error); return NO; }
    p.colorAttachments[0].sourceRGBBlendFactor=MTLBlendFactorSourceAlpha;
    p.colorAttachments[0].destinationRGBBlendFactor=MTLBlendFactorOneMinusSourceAlpha;
    p.vertexFunction=[lib newFunctionWithName:@"smokeVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"smokeFragment"];
    smokePipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!smokePipeline) { NSLog(@"Smoke pipeline failed %@",error); return NO; }
    if (rainCount) {
        p.vertexFunction=[lib newFunctionWithName:@"rainVertex"];
        p.fragmentFunction=[lib newFunctionWithName:@"rainFragment"];
        rainPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!rainPipeline) { NSLog(@"Rain pipeline failed %@",error); return NO; }
        p.vertexFunction=[lib newFunctionWithName:@"rainHitVertex"];
        p.fragmentFunction=[lib newFunctionWithName:@"rainHitFragment"];
        rainHitPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!rainHitPipeline) { NSLog(@"Rain impact pipeline failed %@",error); return NO; }
    }
    p.vertexFunction=[lib newFunctionWithName:@"casingVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"casingFragment"];
    casingPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!casingPipeline) { NSLog(@"Casing pipeline failed %@",error); return NO; }
    p.vertexFunction=[lib newFunctionWithName:@"decalVertex"];
    p.fragmentFunction=[lib newFunctionWithName:@"decalFragment"];
    decalPipeline=[self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!decalPipeline) { NSLog(@"Bullet decal pipeline failed %@",error); return NO; }
    MTLDepthStencilDescriptor *d = [MTLDepthStencilDescriptor new];
    d.depthCompareFunction = MTLCompareFunctionLess;
    d.depthWriteEnabled = YES;
    depth = [self.device newDepthStencilStateWithDescriptor:d];
    d.depthWriteEnabled = NO;
    effectDepth = [self.device newDepthStencilStateWithDescriptor:d];
    return queue && samples && weights && depth && effectDepth;
}
- (void)setLandmarks:(const float *)xyz count:(size_t)count {
    points = [NSData dataWithBytes:xyz length:count*4*sizeof(float)];
    labels = [NSMutableArray array];
    NSArray *names = @[@"Base", @"Tower", @"Bridge", @"Tunnel", @"Vehicle pad"];
    for (size_t i = 0; i < count; ++i) {
        NSUInteger kind = (NSUInteger)xyz[i*4+3];
        MapLabel *label = [[MapLabel alloc] initWithFrame:NSZeroRect];
        label.editable = NO;
        label.selectable = NO;
        label.bezeled = NO;
        label.backgroundColor = [NSColor colorWithWhite:0.06 alpha:0.83];
        label.drawsBackground = YES;
        label.textColor = kind == 0 ? NSColor.systemYellowColor : NSColor.whiteColor;
        label.font = [NSFont monospacedSystemFontOfSize:11 weight:NSFontWeightMedium];
        label.stringValue = [NSString stringWithFormat:@" %@  %.0f, %.0f, %.0f ",
            names[kind],xyz[i*4],xyz[i*4+1],xyz[i*4+2]];
        [label sizeToFit];
        label.hidden = YES;
        [self addSubview:label];
        [labels addObject:label];
    }
}

// Match the Metal projection in logical view points. Labels deliberately
// remain visible through the terrain so underground origins can be checked.
- (void)projectLandmarks {
    const float *xyz = points.bytes;
    NSSize size = self.bounds.size;
    for (NSUInteger i = 0; i < labels.count; ++i) {
        MapLabel *label = labels[i];
        simd_float3 d = (simd_float3){xyz[i*4],xyz[i*4+1],xyz[i*4+2]} - frame.eyeAspect.xyz;
        float z = simd_dot(d,frame.forward.xyz);
        if (!showLabels || z < 0.15 || z > 4000) { label.hidden = YES; continue; }
        float x = simd_dot(d,frame.right.xyz)*frame.forward.w/(z*frame.eyeAspect.w);
        float y = simd_dot(d,frame.up.xyz)*frame.forward.w/z;
        label.hidden = fabsf(x)>1 || fabsf(y)>1;
        if (label.hidden) continue;
        if (self.isFlipped) y = -y;
        [label setFrameOrigin:NSMakePoint(round((size.width*(1+x)-label.frame.size.width)/2),
                                          round((size.height*(1+y)-label.frame.size.height)/2))];
    }
}
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)capturesButtons { return playing && captured; }
- (void)captureMouse:(BOOL)enabled {
    if (enabled == captured) return;
    if (enabled && !self.window.isKeyWindow) return;
    if (CGAssociateMouseAndMouseCursorPosition(!enabled) != kCGErrorSuccess) return;
    captured = enabled;
    waitingForRelativeMotion = NO;
    if (enabled) {
        // Decoupling preserves the old pointer location, even over another
        // window. Keep clicks inside the play area during relative look.
        NSPoint old = NSEvent.mouseLocation;
        CGFloat top = NSMaxY(NSScreen.screens.firstObject.frame);
        cursorBeforeCapture = CGPointMake(old.x,top-old.y);
        NSPoint center = NSMakePoint(NSMidX(self.bounds),NSMidY(self.bounds));
        NSPoint absolute = [self.window convertPointToScreen:[self convertPoint:center toView:nil]];
        [NSCursor hide];
        waitingForRelativeMotion =
            CGWarpMouseCursorPosition(CGPointMake(absolute.x,top-absolute.y)) == kCGErrorSuccess;
        captureStarted = NSProcessInfo.processInfo.systemUptime;
    } else {
        if (self.window.isKeyWindow) CGWarpMouseCursorPosition(cursorBeforeCapture);
        [NSCursor unhide];
    }
}
- (void)windowDidBecomeKey:(NSNotification *)note {
    if (playing && menu.hidden && !player.continueButton[2]) [self captureMouse:YES];
}
- (void)windowWillClose:(NSNotification *)note {
    [radio resetRadio];
    [overlay silence];
    firing = queuedFire = NO;
    [self captureMouse:NO];
    playing = NO;
    [benchmarkTimer invalidate];
    [pairedTimer invalidate];
    [NSApp stop:nil];
}

- (void)toggleBenchmark {
    BOOL uncapped = !benchmarkTimer;
    fpsLabel.hidden = directCTF && playing && !uncapped;
    [benchmarkTimer invalidate];
    benchmarkTimer = nil;
    ++timingGeneration;
    fpsStart = previous = 0;
    fpsLabel.stringValue = uncapped ? @"Uncapped · measuring…" : @"— FPS";
    self.paused = YES;
    ((CAMetalLayer *)self.layer).displaySyncEnabled = !uncapped;
    if (uncapped) {
        // Drive MTKView manually as fast as the run loop and drawable pool allow.
        __weak Landscape *weakView = self;
        benchmarkTimer = [NSTimer timerWithTimeInterval:0 repeats:YES block:^(NSTimer *timer) {
            @autoreleasepool {
                Landscape *view = weakView;
                if (view.window.occlusionState & NSWindowOcclusionStateVisible) [view draw];
            }
        }];
        [NSRunLoop.mainRunLoop addTimer:benchmarkTimer forMode:NSRunLoopCommonModes];
    } else {
        self.preferredFramesPerSecond = 60;
        self.paused = NO;
    }
}
- (void)windowDidResignKey:(NSNotification *)note {
    [radio resetRadio];
    [overlay silence];
    firing = queuedFire = NO;
    [self captureMouse:NO];
    mouseJet = queuedJump = NO;
    fast = NO;
    if (pairedCTF && playing) {
        if ([keys containsObject:@"packAction"]) {
            [keys removeObject:@"packAction"];
            [self advancePlayer:0 action:8192];
        }
        if ([keys containsObject:@"g"]) [self advancePlayer:0 action:0 weaponKey:16];
        if ([keys containsObject:@"b"]) [self advancePlayer:0 action:0 weaponKey:20];
    }
    [keys removeAllObjects];
}
// A paired window may never have been key. Keep both clocks running
// independently of focus and drawable availability, on the main thread.
- (void)startPairedClock {
    if (!pairedCTF || pairedTimer) return;
    __weak Landscape *weakView = self;
    __block CFTimeInterval last=CACurrentMediaTime();
    pairedTimer=[NSTimer timerWithTimeInterval:1./60 repeats:YES block:^(NSTimer *timer) {
        Landscape *view=weakView;
        if (!view) { [timer invalidate]; return; }
        CFTimeInterval now=CACurrentMediaTime();
        [view advancePlayer:now-last action:0];
        last=now;
    }];
    [NSRunLoop.mainRunLoop addTimer:pairedTimer forMode:NSRunLoopCommonModes];
}
- (void)advancePlayer:(double)seconds action:(unsigned)buttons {
    [self advancePlayer:seconds action:buttons weaponKey:0];
}
- (void)advancePlayer:(double)seconds action:(unsigned)buttons weaponKey:(unsigned)key {
    PlayerFrame state = { .eye = {eye.x, eye.y, eye.z}, .weaponKey=key };
    float forward = [keys containsObject:@"w"] - [keys containsObject:@"s"];
    float right = [keys containsObject:@"d"] - [keys containsObject:@"a"];
    if (messageKey) {
        [messageKey getCharacters:state.messageKey range:NSMakeRange(0,MIN(messageKey.length,16))];
        messageKey=nil;
    }
    memcpy(state.debriefClick,clickRequest,sizeof clickRequest);
    memset(clickRequest,0,sizeof clickRequest);
    memcpy(state.debriefScroll,scrollRequest,sizeof scrollRequest);
    memset(scrollRequest,0,sizeof scrollRequest);
    state.chatAction=chatAction;
    chatAction=0;
    state.viewportWidth=(unsigned)NSWidth(self.bounds);
    state.pitch = pitch;
    state.look[0]=cameraLook.x;
    state.look[1]=cameraLook.y;
    cameraLook=(simd_float2){0,0};
    state.packDown = [keys containsObject:@"packAction"];
    buttons |= (power.x & 255u) << 16; // Manual generator outage preview.
    if (thirdPerson) buttons |= 16384;
    if (firing || queuedFire) buttons |= 16;
    queuedFire = NO;
    if (queuedJump || [keys containsObject:@" "]) buttons |= Jump;
    if (menu.hidden && ((fast && !player.chatEditing) || mouseJet)) buttons |= Jet;
    queuedJump = NO;
    int result=updatePlayer(simulation, &state, seconds, yaw, forward, right, buttons, !menu.hidden);
    if (result==3) {
        [self.window performClose:nil];
        return;
    }
    if (result==2 && !menu.hidden) { [self inventoryEvent:InventoryDismiss x:0 y:0]; [self captureMouse:YES]; } // CloseHud for inventoryScreen
    if (!result) {
        if (buttons & (3u<<7)) {
            playerLabel.stringValue = player.placed>=12 ? @"  Target limit reached    X clear  " :
                @"  Aim at clear, level ground 3–180 m away  ";
            lastHUD = CACurrentMediaTime()+1.2;
            return;
        }
        NSBeep();
        return;
    }
    if (state.spawnLook[1]) {
        yaw=state.spawnLook[0];
        pitch=0;
    }
    if (state.pilot) {
        yaw=state.pilotLook[0];
        pitch=state.pilotLook[1];
    }
    if (player.weapon != state.weapon) equippedAt = CACurrentMediaTime();
    for (NSUInteger i=0;i<generatorCount;i++)
        if (power.x & (1u<<i)) state.generatorHum[i][0]=0;
    if (menu.active!=state.activeLoadout || menu.queued!=state.queuedLoadout) {
        menu.active=state.activeLoadout;
        menu.queued=state.queuedLoadout;
        menu.needsDisplay=YES;
        lastHUD=0;
    }
    if (player.objectiveRect[3]!=state.objectiveRect[3] || player.objectiveRect[1]!=state.objectiveRect[1])
        noticeBottom.constant=-fmax(18,state.objectiveRect[1]+state.objectiveRect[3]+6);
    if (playing && !!player.continueButton[2] != !!state.continueButton[2]) {
        [keys removeAllObjects];
        firing=queuedFire=mouseJet=queuedJump=NO;
        if (!menu.hidden) [self inventoryEvent:InventoryDismiss x:0 y:0];
        resultScroll=0;
        [self captureMouse:!state.continueButton[2]];
    }
    player = state;
    if (!pairedCTF || self.window.isKeyWindow) [overlay update:state skiing:(buttons & Jump)!=0];
    eye = (simd_float3){state.eye[0], state.eye[1], state.eye[2]};
    if ((buttons & (Place | Respawn)) || (!playing && state.spawnLook[1])) {
        playing = YES;
        pitch = -0.12;
        overlay.hidden = NO;
        // Direct matches already render notices in the scripted ChatHud.
        playerLabel.hidden = directCTF;
        fpsLabel.hidden = directCTF && !benchmarkTimer;
        [self captureMouse:YES];
        lastHUD = 0;
        equippedAt = CACurrentMediaTime();
    }
    double now = CACurrentMediaTime();
    if (state.hudLine[0]) {
        playerLabel.stringValue=[NSString stringWithFormat:@"  %s  ",state.hudLine];
        lastHUD=now+1;
        return;
    }
    if (state.pilot) {
        playerLabel.stringValue=@"  Pilot    Space to dismount  ";
        lastHUD=now;
        return;
    }
    if (state.remote) {
        if (now-lastHUD>=0.1 || key==17) {
            playerLabel.stringValue=[NSString stringWithFormat:@"  Camera %u    C switch    Esc return  ",state.remote];
            lastHUD=now;
        }
        return;
    }
    if (now-lastHUD >= 0.08 || (buttons & (31u<<7))) {
        NSString *mode = state.jetting ? @"JET" : !state.grounded ? @"AIR" :
                         (buttons & Jump) ? @"SKI" : @"GROUND";
        NSString *detail = @"Tab view    Return loadouts    1–4 weapons    5 pack    6 plasma    7 blaster    8 laser    9 ELF    0 lance    K missiles    L designate    Ctrl-R throw    T/Y/U targets    Ctrl allies";
        if (!directCTF && (state.activeLoadout || state.wornPack!=RepairPack)) {
            const LoadoutInfo *kit=&menu.items[state.activeLoadout];
            NSString *pack=state.satchelLinked ? @"    Satchel deployed    5 detonate when armed" :
                state.wornPack==EnergyPack ? @"    Energy Pack    Ctrl-R throw" :
                state.wornPack==SatchelPack ? @"    Satchel charge    5 deploy" :
                state.wornPack==AmmoPack ? @"    Ammunition Pack    Ctrl-R throw" :
                (state.wornPack==MotionPack || state.wornPack==PulsePack || state.wornPack==InventoryPack) ? @"    Ctrl-R throw" :
                state.wornPack==JammerPack ? (state.jamming ? @"    Jamming    5 disable" : @"    5 jam    Ctrl-R throw") :
                state.wornPack==CloakingPack ? (state.cloaked ? @"    Cloaked    5 disable" : state.cloakActive ? @"    Revealed" : @"    5 cloak    Ctrl-R throw") :
                state.wornPack==ShieldPack ? (state.shieldActive ? @"    Shield ON    5 disable" : @"    5 shield    Ctrl-R throw") :
                state.wornPack==RepairPack ? @"    5 repair gun    Ctrl-R throw" :
                (state.activeRepair || kit->packKind) ? @"    No pack" : @"";
            detail=[NSString stringWithFormat:@"%@    %@%@    Tab view    Return loadouts",
                @(menu.items[state.armourOrder].armour),@(kit->name),pack];
        }
        if (directCTF) {
            detail=@"1–6 weapon slots    Wheel cycle    Q repair kit    R pack    Ctrl-F throw flag    F2 score";
        } else if (state.placed || state.targetMode || state.returnFire || state.motionSensors) {
            NSString *hit = @"";
            if (state.lastClass) {
                NSString *kind = @[@"Light",@"Medium",@"Heavy"][state.lastClass-1];
                NSString *health = state.lastHealth>0 ? [NSString stringWithFormat:@"%.0f%% left",100*state.lastHealth] : @"destroyed";
                hit = [NSString stringWithFormat:@"%@  −%.3f  %@    ", kind, state.lastDamage, health];
            }
            NSString *motion = @[@"Still",@"Walk",@"Run",@"Run flags",@"Defend base",@"CTF"][state.targetMode];
            detail = [NSString stringWithFormat:@"%@%u/%u    M %@    J fire %@    Ctrl-J %@    H boxes    X clear",hit,state.targetCount,state.placed,motion,state.returnFire ? @"ON" : @"off",state.motionSensors ? (state.deployedNetwork ? @"Network" : @"Motion sensor") : @"Sight"];
        }
        if (state.unarmed) detail=@"Unarmed    Select a carried weapon or pick one up";
        else if (state.weapon==10) {
            NSString *lock=(state.missileStatus&4)?@"LOCKED":(state.missileStatus&2)?@"Tracking":@"Searching";
            detail=directCTF ? [@"Missile    " stringByAppendingString:lock] : [NSString stringWithFormat:@"Missile    %@    N  Practice jet heat %@    Ctrl-N  Flare",lock,(state.missileStatus&1)?@"ON":@"OFF"];
        }
        if (state.targetRange>=0)
            detail=[NSString stringWithFormat:@"Laser designation    %.1f m",state.targetRange];
        if (state.elfEnergy>=0)
            detail=[NSString stringWithFormat:@"ELF    Target energy %.0f%%",100*state.elfEnergy];
        NSString *packKey=directCTF ? @"R" : @"5";
        if (state.generator[0]>0) {
            NSString *restore=directCTF ? @"" : @"    R restore";
            unsigned bit=1u<<((unsigned)state.generator[0]-1);
            detail = (state.destroyedGenerators & bit) ?
                [NSString stringWithFormat:@"Generator %.0f destroyed%@",state.generator[0],restore] :
                state.generator[2]>0 ?
                [NSString stringWithFormat:@"Generator %.0f    Shield %.0f%%    Integrity %.0f%%",state.generator[0],100*state.generator[1],100*state.generator[2]] :
                [NSString stringWithFormat:@"Generator %.0f disabled%@",state.generator[0],restore];
        }
        if (state.sensorStatus[0]>0) {
            NSString *sensor=state.sensorStatus[0]==1 ? @"Motion sensor" : @"Pulse sensor";
            NSString *condition=state.sensorStatus[1]<=0 ? @"destroyed" : state.sensorStatus[2]>0 ? @"online" : @"disabled";
            detail=[NSString stringWithFormat:@"%@ %@    Integrity %.0f%%",sensor,condition,100*state.sensorStatus[1]];
        }
        if (state.weapon==4 && (state.repairTarget || !state.sensorStatus[0])) {
            detail = state.repairTarget==13 ?
                [NSString stringWithFormat:@"Repairing inventory station    %.0f%%    %.1f m",100*state.repairFraction,state.repairDistance] :
                state.repairTarget==12 ?
                [NSString stringWithFormat:@"Repairing turret    %.0f%%    %.1f m",100*state.repairFraction,state.repairDistance] :
                state.repairTarget==11 ?
                [NSString stringWithFormat:@"Repairing armour    %.0f%%    %.1f m",100*state.repairFraction,state.repairDistance] :
                state.repairTarget>=9 ?
                [NSString stringWithFormat:@"Repairing %@ sensor    %.0f%%    %.1f m",
                    state.repairTarget==9 ? @"motion" : @"pulse",100*state.repairFraction,state.repairDistance] :
                state.repairTarget>0 ?
                [NSString stringWithFormat:@"Repairing generator %d    %.0f%%    %.1f m",
                    state.repairTarget,100*state.repairFraction,state.repairDistance] :
                state.repairTarget<0 ? @"Repairing armour" :
                [NSString stringWithFormat:@"Repair gun    Hold fire within %.0f m    %@ stow    Ctrl-R throw",repairParams[3],packKey];
        }
        if (state.charges)
            detail=[detail stringByAppendingFormat:@"    %@ deploy (%u)",packKey,state.charges];
        if (state.sensorCount[0]+state.sensorCount[1])
            detail=[detail stringByAppendingFormat:@"    %u deployed    %@",state.sensorCount[0]+state.sensorCount[1],
                state.motionSensors ? @"Enemy sensors" :
                [NSString stringWithFormat:@"%u contacts",state.contacts]];
        else if (state.contacts)
            detail=[detail stringByAppendingFormat:@"    %u sensor contacts",state.contacts];
        switch (state.stationStatus) {
            case 1: detail = @"Inventory station    No power"; break;
            case 2: detail = @"Inventory station    Activating"; break;
            case 3: detail = @"Resupplied    Repairing armour"; break;
            case 4: detail = @"Inventory station    Step off to reuse"; break;
        }
        if (!directCTF && (state.activeLoadout!=state.queuedLoadout || state.activeRepair!=state.queuedRepair) && !state.stationStatus)
            detail=[NSString stringWithFormat:@"Next station    %@%@    Return loadouts",@(menu.items[state.queuedLoadout].name),
                state.queuedRepair ? @"    Repair Pack" : @""];
        if (state.motionSensors && state.deployedNetwork && !state.sensorCount[0] && !state.sensorCount[1])
            detail=@"Sensor network destroyed    Ctrl-J sight    X clear";
        if (state.ping) detail=[@"PULSE DETECTED    " stringByAppendingString:detail];
        playerLabel.stringValue = [NSString stringWithFormat:
            @"  %@    %.1f m/s    Energy %.0f%%    ·    %@  ",
            mode, state.speed, state.energy * 100.0,detail];
        lastHUD = now;
    }
}
- (void)togglePower {
    float nearest = INFINITY;
    unsigned bank = 0;
    for (NSUInteger i=0; i<generatorCount; i++) {
        float distance = simd_distance(eye, generators[i].xyz);
        if (distance < nearest) {
            nearest = distance;
            bank = (unsigned)generators[i].w;
        }
    }
    power.x ^= bank;
}
- (void)inventoryEvent:(unsigned)kind x:(int)x y:(int)y {
    unsigned audio=0;
    int result=menu.input(menu.screen,simulation,kind,x,y,menu.bitmap.bitmapData,&audio);
    [menu feedback:audio];
    if (kind==InventoryDismiss) {menu.hidden=YES;return;}
    if (result==-2) return;
    if (!result) { menu.needsDisplay=YES; return; }
    menu.hidden=YES;
    [self captureMouse:YES];
    unsigned action=pairedCTF && result>0 ? ((unsigned)result+1)<<24 : 0;
    [self advancePlayer:0 action:action];
}
- (void)keyDown:(NSEvent *)event {
    BOOL canTalk=replayCount || (playing && menu.hidden && !player.chatEditing &&
        !player.continueButton[2] && !player.scorePixels);
    if ([radio consume:event enabled:canTalk]) return;
    if (canTalk && event.keyCode==101) { // F9, toggleHudTargets
        if (!event.isARepeat) {
            marker.beacon.visible=marker.beacon.next[marker.beacon.visible];
            overlay.beaconStyle=marker.beacon;
            overlay.needsDisplay=YES;
        }
        return;
    }
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (replayCount) {
        if ([key isEqualToString:@"f"]) {
            if (!event.isARepeat) [self toggleBenchmark];
            return;
        }
        if (event.keyCode==116 || event.keyCode==121) chatAction=event.keyCode==116 ? 2 : 3;
        if (!event.isARepeat && (event.modifierFlags & NSEventModifierFlagShift) &&
            [key isEqualToString:@"p"]) chatAction=1;
        if (event.keyCode==53) [self.window performClose:nil];
        if (event.keyCode==123) replayTime=fmax(0,replayTime-5);
        if (event.keyCode==124) replayTime=fmin(replayEnd,replayTime+5);
        if (!event.isARepeat && nextShot && [key isEqualToString:@"n"]) {
            double shot=nextShot*(double)replayStep;
            replayTime=shot-replayTime>0.55 ? shot-0.5 : shot;
            replayPaused=NO;
            shotSound=0;
        }
        if (!event.isARepeat && event.keyCode==49) {
            if (replayTime>=replayEnd) replayTime=0;
            replayPaused=!replayPaused;
        }
        if (!event.isARepeat && [key isEqualToString:@"r"]) {
            replayTime=0;
            replayPaused=NO;
        }
        replaySecond=-1;
        return;
    }
    if (playing && player.continueButton[2]) {
        if (event.keyCode==53) {
            if (!event.isARepeat) [self advancePlayer:0 action:0 weaponKey:23];
        } else if (!(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagFunction))) {
            messageKey=event.characters;
            [self advancePlayer:0 action:0];
        }
        return;
    }
    if (playing && (player.chatEditing ||
        (menu.hidden && !player.scorePixels && player.chatKey && key.length==1 &&
         ([key characterAtIndex:0]==player.chatKey || [key characterAtIndex:0]==player.teamChatKey) &&
         !(event.modifierFlags & (NSEventModifierFlagShift|NSEventModifierFlagControl|NSEventModifierFlagCommand|NSEventModifierFlagOption))))) {
        if (event.keyCode==53) messageKey=@"\033";
        else if (event.keyCode==126 || event.keyCode==125) messageKey=key;
        else if (!(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagFunction))) {
            messageKey=event.characters;
        }
        if (messageKey) [self advancePlayer:0 action:0];
        return;
    }
    if (playing && menu.hidden && (event.keyCode==120 || (event.keyCode==53 && player.scorePixels))) {
        if (!event.isARepeat) [self advancePlayer:0 action:0 weaponKey:23];
        return;
    }
    if (playing && menu.hidden && ([key isEqualToString:@"c"] || (player.remote && event.keyCode==53))) {
        if (event.isARepeat || [keys containsObject:@"g"] || [keys containsObject:@"packAction"]) return;
        [keys removeAllObjects];
        firing=queuedFire=mouseJet=queuedJump=NO;
        cameraLook=(simd_float2){0,0};
        lastHUD=0;
        [self advancePlayer:0 action:0 weaponKey:event.keyCode==53 ? 18 : 17];
        return;
    }
    if (playing && player.remote) return;
    if (playing && menu.hidden && event.keyCode==48) {
        if (!event.isARepeat) thirdPerson=!thirdPerson;
        return;
    }
    if (playing && menu.hidden && (event.keyCode==36 || event.keyCode==76)) {
        if (event.isARepeat || player.scorePixels) return;
        [keys removeAllObjects];
        firing=queuedFire=mouseJet=queuedJump=NO;
        menu.hidden=NO;
        [self captureMouse:NO];
        [self inventoryEvent:InventoryOpen x:(int)menu.queued y:0];
        return;
    }
    if (!menu.hidden) {
        if (event.isARepeat && (event.keyCode==36 || event.keyCode==76 || event.keyCode==53)) return;
        switch (event.keyCode) {
            case 53: [self inventoryEvent:InventoryEscape x:0 y:0]; break;
            case 36: case 76: [self inventoryEvent:InventoryAccept x:0 y:0]; break;
            case 126: case 125: [self inventoryEvent:InventoryMove x:event.keyCode==126?-1:1 y:0]; break;
            default:
                if (event.characters.length==1 && !(event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl)))
                    [self inventoryEvent:InventoryKey x:[event.characters characterAtIndex:0] y:0];
                break;
        }
        return;
    }
    if (event.keyCode == 53 && !event.isARepeat) [self.window performClose:nil];
    else if (playing && (event.keyCode==116 || event.keyCode==121)) {
        chatAction=event.keyCode==116 ? 2 : 3;
        [self advancePlayer:0 action:0];
    }
    else if (playing && [key isEqualToString:@"p"] && (event.modifierFlags & NSEventModifierFlagShift)) {
        if (!event.isARepeat) {
            chatAction=1;
            [self advancePlayer:0 action:0];
        }
    }
    else if ([key isEqualToString:@"p"] && !pairedCTF) {
        if (event.isARepeat) return;
        mouseJet = queuedJump = NO;
        if (playing) {
            playing = thirdPerson = NO;
            [overlay silence];
            firing = queuedFire = NO;
            [self captureMouse:NO];
            overlay.hidden = YES;
            playerLabel.hidden = YES;
            fpsLabel.hidden = NO;
        } else {
            [self advancePlayer:0 action:Place];
        }
    }
    else if (playing && [key isEqualToString:(directCTF ? @"r" : @"5")] &&
             !(event.modifierFlags & NSEventModifierFlagControl)) {
        if (!event.isARepeat) {
            [keys addObject:@"packAction"];
            [self advancePlayer:0 action:8192];
        }
    }
    else if (playing && [@[@"1",@"2",@"3",@"4",@"5",@"6",@"7",@"8",@"9",@"0"] containsObject:key]) {
        if (!event.isARepeat) [self advancePlayer:0 action:0 weaponKey:(key.intValue ?: 10)];
    }
    else if (playing && [@[@"t",@"y",@"u",@"x"] containsObject:key]) {
        if (!event.isARepeat) {
            unsigned command = (unsigned)[@[@"t",@"y",@"u",@"x"] indexOfObject:key]+1;
            [self advancePlayer:0 action:(command<<7) | ((event.modifierFlags & NSEventModifierFlagControl) ? 32u : 0u)];
        }
    }
    else if (playing && directCTF && [key isEqualToString:@"q"]) {
        if (!event.isARepeat) [self advancePlayer:0 action:0 weaponKey:26];
    }
    else if (playing && event.keyCode==38) { // J, Ctrl-J
        if (!event.isARepeat) [self advancePlayer:0 action:(event.modifierFlags & NSEventModifierFlagControl) ? 3072 : 2048];
    }
    else if (playing && [key isEqualToString:@"m"]) {
        if (!event.isARepeat) [self advancePlayer:0 action:1024];
    }
    else if (playing && key.length==1 && [key characterAtIndex:0]==marker.beacon.key) {
        if (!event.isARepeat) {
            if (event.modifierFlags & NSEventModifierFlagShift) showHitboxes = !showHitboxes;
            else [self advancePlayer:0 action:0 weaponKey:31];
        }
    }
    else if (playing && (event.modifierFlags & NSEventModifierFlagControl) && event.keyCode==15) {
        if (!event.isARepeat) [self advancePlayer:0 action:32768];
    }
    else if ([key isEqualToString:@"r"]) {
        if (playing) [self advancePlayer:0 action:Respawn];
        else [self resetCamera];
    }
    else if (playing && [key isEqualToString:@" "]) {
        if (!event.isARepeat) queuedJump = YES;
        [keys addObject:key];
    }
    else if (playing && event.keyCode==45) { // N, Ctrl-N
        if (!event.isARepeat) [self advancePlayer:0 action:0 weaponKey:((event.modifierFlags & NSEventModifierFlagControl)?14:13)];
    }
    else if (playing && directCTF && event.keyCode==40 && (event.modifierFlags & NSEventModifierFlagControl)) {
        if (!event.isARepeat) [self advancePlayer:0 action:0 weaponKey:27];
    }
    else if (playing && [key isEqualToString:@"k"]) {
        if (!event.isARepeat) [self advancePlayer:0 action:0 weaponKey:12];
    }
    else if ([key isEqualToString:@"l"]) {
        if (!event.isARepeat) {
            if (playing) [self advancePlayer:0 action:0 weaponKey:11];
            else showLabels = !showLabels;
        }
    }
    else if ([key isEqualToString:@"o"]) {
        if (!event.isARepeat) [self togglePower];
    }
    else if ([key isEqualToString:@"i"]) {
        if (!event.isARepeat) hideLightmaps = !hideLightmaps;
    }
    else if (playing && [key isEqualToString:@"b"]) {
        if (!event.isARepeat) {
            [keys addObject:key];
            [self advancePlayer:0 action:0 weaponKey:19];
        }
    }
    else if ([key isEqualToString:@"b"]) {
        if (!event.isARepeat) hideBuildings = !hideBuildings;
    }
    else if ([key isEqualToString:@"v"]) {
        if (!event.isARepeat) hidePlants = !hidePlants;
    }
    else if (playing && [key isEqualToString:@"g"]) {
        if (!event.isARepeat) {
            [keys addObject:key];
            [self advancePlayer:0 action:0 weaponKey:15];
        }
    }
    else if ([key isEqualToString:@"g"]) {
        if (!event.isARepeat) overview = !overview;
    }
    else if (playing && event.keyCode==3 && (event.modifierFlags & NSEventModifierFlagControl)) {
        if (!event.isARepeat) {
            [keys addObject:@"flagPass"];
            [self advancePlayer:0 action:0 weaponKey:21];
        }
    }
    else if ([key isEqualToString:@"f"]) {
        if (!event.isARepeat) [self toggleBenchmark];
    }
    else if (key) [keys addObject:key];
}
- (void)keyUp:(NSEvent *)event {
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (playing && event.keyCode==3 && [keys containsObject:@"flagPass"]) {
        [keys removeObject:@"flagPass"];
        [self advancePlayer:0 action:0 weaponKey:22];
    }
    BOOL releaseMine=playing && [key isEqualToString:@"b"] && [keys containsObject:key];
    BOOL releaseGrenade=playing && [key isEqualToString:@"g"] && [keys containsObject:key];
    BOOL releasePack=playing && [key isEqualToString:(directCTF ? @"r" : @"5")] && [keys containsObject:@"packAction"];
    if (releasePack) [keys removeObject:@"packAction"];
    if (key) [keys removeObject:key];
    if (releaseMine) [self advancePlayer:0 action:0 weaponKey:20];
    if (releaseGrenade) [self advancePlayer:0 action:0 weaponKey:16];
    if (releasePack) [self advancePlayer:0 action:8192];
}
- (void)flagsChanged:(NSEvent *)event {
    fast = (event.modifierFlags & NSEventModifierFlagShift) != 0;
}
- (NSPoint)debriefPoint:(NSEvent *)event {
    NSPoint p=[self convertPoint:event.locationInWindow fromView:nil];
    CGFloat scale=fmin(1,fmin(NSWidth(self.bounds)/640,NSHeight(self.bounds)/480));
    if (scale<=0) return NSMakePoint(-1,-1);
    return NSMakePoint(320+(p.x-NSMidX(self.bounds))/scale,
                       240+(self.isFlipped ? 1 : -1)*(p.y-NSMidY(self.bounds))/scale);
}
- (void)scrollWheel:(NSEvent *)event {
    if (!menu.hidden) {
        if (event.scrollingDeltaY && event.momentumPhase==NSEventPhaseNone)
            [self inventoryEvent:InventoryScroll x:event.scrollingDeltaY>0?-1:1 y:0];
        return;
    }
    if (playing && player.continueButton[2]) {
        NSPoint p=[self debriefPoint:event];
        CGFloat delta=event.scrollingDeltaY;
        if (!NSPointInRect(p,NSMakeRect(0,0,640,480)) || !isfinite(delta) || !delta) return;
        if (event.hasPreciseScrollingDeltas) {
            if (event.phase==NSEventPhaseBegan || delta*resultScroll<0) resultScroll=0;
            resultScroll+=delta;
            if (fabs(resultScroll)<16) return;
            resultScroll=0;
        }
        scrollRequest[0]=(int)p.x;
        scrollRequest[1]=(int)p.y;
        scrollRequest[2]=delta>0 ? 1 : -1;
        [self advancePlayer:0 action:0];
        return;
    }
    if (!directCTF || !playing || !captured || !menu.hidden || player.remote || player.pilot ||
        event.momentumPhase != NSEventPhaseNone) return;
    CGFloat delta=event.scrollingDeltaY;
    if (!isfinite(delta) || delta==0) return;
    if (event.hasPreciseScrollingDeltas) {
        if (event.phase==NSEventPhaseBegan || delta*weaponScroll<0) weaponScroll=0;
        weaponScroll+=delta;
        if (fabs(weaponScroll)<24) return;
        weaponScroll=0;
    }
    [self advancePlayer:0 action:0 weaponKey:delta>0 ? 24 : 25];
}
- (void)mouseMoved:(NSEvent *)event {
    if (!menu.hidden) {
        NSPoint p=[self debriefPoint:event];
        [self inventoryEvent:InventoryHover x:(int)floor(p.x) y:(int)floor(p.y)];
        return;
    }
    if (playing && player.continueButton[2]) {
        NSPoint point=[self debriefPoint:event];
        // Coalesce hover changes until the next frame.
        clickRequest[0]=1+(unsigned)fmin(639,fmax(0,point.x));
        clickRequest[1]=1+(unsigned)fmin(479,fmax(0,point.y));
        clickRequest[2]=2;
    } else if (playing && captured) [self mouseDragged:event];
}
- (void)mouseDown:(NSEvent *)event {
    if (!menu.hidden) {
        NSPoint p=[self debriefPoint:event];
        [self inventoryEvent:InventoryClick x:(int)floor(p.x) y:(int)floor(p.y)];
        return;
    }
    if (playing && player.continueButton[2]) {
        NSPoint point=[self debriefPoint:event];
        if (NSPointInRect(point,NSMakeRect(0,0,640,480))) {
            clickRequest[0]=1+(unsigned)point.x;
            clickRequest[1]=1+(unsigned)point.y;
            clickRequest[2]=0;
            [self advancePlayer:0 action:0];
        }
        return;
    }
    if (playing && menu.hidden && !player.remote) firing = queuedFire = YES;
}
- (void)mouseUp:(NSEvent *)event { firing = NO; }
- (void)rightMouseDown:(NSEvent *)event { mouseJet = playing && !player.continueButton[2] && menu.hidden && !player.remote; }
- (void)rightMouseUp:(NSEvent *)event { mouseJet = NO; }
- (void)rightMouseDragged:(NSEvent *)event {
    if (playing) [self mouseDragged:event];
}
- (void)mouseDragged:(NSEvent *)event {
    if (playing && player.continueButton[2] && event.type==NSEventTypeLeftMouseDragged) {
        NSPoint point=[self debriefPoint:event];
        clickRequest[0]=1+(unsigned)fmin(639,fmax(0,point.x));
        clickRequest[1]=1+(unsigned)fmin(479,fmax(0,point.y));
        clickRequest[2]=1;
        [self advancePlayer:0 action:0];
        return;
    }
    if (playing && (!captured || event.timestamp < captureStarted)) return;
    CGFloat dx = event.deltaX, dy = event.deltaY;
    if (!isfinite(dx) || !isfinite(dy) || (dx == 0 && dy == 0)) return;
    // The first relative delta can include the cursor warp, even if the
    // mouse was stationary for several seconds after entering player mode.
    if (waitingForRelativeMotion) {
        waitingForRelativeMotion = NO;
        return;
    }
    if (!menu.hidden) return;
    if (playing && (player.remote || player.pilot)) {
        cameraLook+=(simd_float2){dx*0.005f,-dy*0.005f};
        return;
    }
    yaw += dx * 0.005;
    pitch = fminf(1.54,fmaxf(-1.54,pitch-dy*0.005));
}
- (void)installFPSCounter {
    fpsLabel = [[MapLabel alloc] initWithFrame:NSZeroRect];
    fpsLabel.editable = NO;
    fpsLabel.selectable = NO;
    fpsLabel.bezeled = NO;
    fpsLabel.drawsBackground = YES;
    fpsLabel.backgroundColor = [NSColor colorWithWhite:0.04 alpha:0.78];
    fpsLabel.textColor = NSColor.whiteColor;
    fpsLabel.font = [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightSemibold];
    fpsLabel.alignment = NSTextAlignmentCenter;
    fpsLabel.stringValue = @"— FPS";
    fpsLabel.translatesAutoresizingMaskIntoConstraints = NO;
    [self addSubview:fpsLabel];
    playerLabel = [[MapLabel alloc] initWithFrame:NSZeroRect];
    playerLabel.editable = NO;
    playerLabel.selectable = NO;
    playerLabel.bezeled = NO;
    playerLabel.drawsBackground = YES;
    playerLabel.backgroundColor = fpsLabel.backgroundColor;
    playerLabel.textColor = NSColor.whiteColor;
    playerLabel.font = fpsLabel.font;
    playerLabel.hidden = YES;
    playerLabel.translatesAutoresizingMaskIntoConstraints = NO;
    [self addSubview:playerLabel];
    noticeBottom=[playerLabel.bottomAnchor constraintEqualToAnchor:self.bottomAnchor constant:-18];
    [NSLayoutConstraint activateConstraints:@[
        noticeBottom,
        [playerLabel.centerXAnchor constraintEqualToAnchor:self.centerXAnchor],
        [playerLabel.trailingAnchor constraintLessThanOrEqualToAnchor:self.trailingAnchor constant:-190],
        [fpsLabel.topAnchor constraintEqualToAnchor:self.topAnchor constant:12],
        [fpsLabel.centerXAnchor constraintEqualToAnchor:self.centerXAnchor],
        [fpsLabel.widthAnchor constraintGreaterThanOrEqualToConstant:88]
    ]];
}

- (void)recordFrame:(double)time duration:(double)duration generation:(NSUInteger)generation {
    // Ignore callbacks from the previous mode and dropped presentations.
    if (generation != timingGeneration || time <= fpsStart) return;
    double elapsed = time - fpsStart;
    if (fpsStart == 0 || elapsed > 2.0) {
        fpsStart = time;
        sampledFrames = 0;
        gpuSeconds = 0;
        return;
    }
    ++sampledFrames;
    gpuSeconds += duration;
    if (elapsed >= 0.5) {
        double fps = sampledFrames / elapsed;
        fpsLabel.stringValue = benchmarkTimer
            ? [NSString stringWithFormat:@" Uncapped · %.1f FPS · GPU %.2f ms ", fps, 1000 * gpuSeconds / sampledFrames]
            : [NSString stringWithFormat:@"%.1f FPS", fps];
        fpsStart = time;
        sampledFrames = 0;
        gpuSeconds = 0;
    }
}

- (void)drawScene:(id<MTLRenderCommandEncoder>)enc camera:(Frame)camera {
    [enc setDepthStencilState:depth];
    [enc setVertexBytes:&camera length:sizeof(camera) atIndex:1];
    [enc setFragmentBytes:&camera length:sizeof(camera) atIndex:1];
    [enc setFragmentTexture:skyTiles atIndex:1];
    [enc setRenderPipelineState:skyPipeline];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc setRenderPipelineState:pipeline];
    [enc setVertexBuffer:samples offset:0 atIndex:0];
    [enc setVertexBuffer:weights offset:0 atIndex:2];
    [enc setVertexBuffer:holes offset:0 atIndex:3];
    [enc setFragmentTexture:tiles atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:256*256*6];
    if (!hideBuildings || !hidePlants) {
        [enc setRenderPipelineState:buildingPipeline];
        [enc setVertexBuffer:buildings offset:0 atIndex:0];
        [enc setFragmentTexture:buildingTiles atIndex:0];
        [enc setFragmentTexture:lightmaps atIndex:2];
        simd_uint4 supply = {power.x,power.y,player.destroyedGenerators,player.generatorDamageFrames};
        supply.x |= player.disabledGenerators;
        [enc setVertexBytes:&supply length:sizeof(supply) atIndex:3];
        simd_float4 origins[8]={0};
        for (NSUInteger i=0;i<generatorCount;i++) {
            if (supply.x & (1u<<i)) powerStart[i]=camera.options.x;
            // Rewinding past a replay outage restores full power immediately.
            float elapsed=replayCount && !(supply.x & (1u<<i)) ? powerDuration : camera.options.x-powerStart[i];
            origins[i]=simd_make_float4(generators[i].xyz,elapsed/powerDuration);
        }
        [enc setVertexBuffer:powerKeys ?: buildings offset:0 atIndex:4];
        [enc setVertexBytes:origins length:sizeof(origins) atIndex:5];
        // Player mode follows live setPoweredState notifications. Before
        // simulation starts the free camera can still preview any outage.
        uint32_t liveWords = (playing || replayCount) ? player.stationLightWords : 0;
        [enc setVertexBytes:player.jointDamage length:sizeof(player.jointDamage) atIndex:13];
        [enc setVertexBytes:player.padDamage length:MAX(1u,liveWords*16) atIndex:14];
        uint32_t alarmWords = (playing || replayCount) ? player.alarmWords : 0;
        simd_uint4 blink = {0, (uint32_t)(stationPower.length / (8 * sizeof(uint32_t))), liveWords, alarmWords};
        if (stationLights.length) {
            NSUInteger index=(NSUInteger)(camera.options.x*30.0f)%stationLights.length;
            blink.x=((const uint8_t *)stationLights.bytes)[index];
        }
        [enc setVertexBytes:&blink length:sizeof(blink) atIndex:6];
        if (liveWords)
            [enc setVertexBytes:player.stationLights length:2*liveWords*sizeof(uint32_t) atIndex:8];
        else
            [enc setVertexBuffer:stationPower ?: buildings offset:0 atIndex:8];
        [enc setVertexBytes:player.interiorAlarms length:MAX(1u,alarmWords)*sizeof(uint32_t) atIndex:9];
        [enc setVertexBytes:player.nexusLayers length:sizeof(player.nexusLayers) atIndex:12];
        [enc setVertexBytes:player.hiddenPickups length:sizeof(player.hiddenPickups) atIndex:11];
        static const float rest[120][8]={0};
        [enc setVertexBytes:(playing || replayCount) ? (const void *)player.deployment : (const void *)rest length:sizeof(rest) atIndex:10];
        float idle[5][4]={0};
        [enc setVertexBytes:(playing || replayCount) ? player.stationPose : idle length:sizeof(idle) atIndex:7];
        unsigned baked = !hideLightmaps;
        [enc setFragmentBytes:&baked length:sizeof(baked) atIndex:2];
        NSUInteger start = hideBuildings ? structureCount : 0;
        NSUInteger end = hidePlants ? structureCount : vertexCount;
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:start vertexCount:end-start];
        if (!hideBuildings && (powerLightCount || markCount)) {
            [enc setDepthStencilState:effectDepth];
            BOOL damaged=supply.w || supply.z;
            if (playing || replayCount) {
                for (size_t i=0;!damaged && i<sizeof(player.jointDamage);i++) damaged=player.jointDamage[i]!=0;
                for (size_t i=0;!damaged && i<liveWords*16;i++) damaged=player.padDamage[i]!=0;
            }
            if (markCount && damaged) {
                [enc setRenderPipelineState:markPipeline];
                [enc setVertexBuffer:marks offset:0 atIndex:0];
                [enc setDepthBias:-1 slopeScale:-1 clamp:0];
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:markCount];
                [enc setDepthBias:0 slopeScale:0 clamp:0];
            }
            if (powerLightCount) {
                [enc setRenderPipelineState:powerPipeline];
                [enc setVertexBuffer:powerLights offset:0 atIndex:0];
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:powerLightCount];
            }
            [enc setDepthStencilState:depth];
        }
        if (!hideBuildings && (playing || replayCount) && player.stationCount) {
            [enc setDepthStencilState:effectDepth];
            [enc setRenderPipelineState:stationPipeline];
            // The lit pad is coplanar with the unlit surface.
            [enc setDepthBias:-2 slopeScale:-1 clamp:0];
            // Keep each inline upload under 4 KiB and on a triangle boundary.
            for (size_t i=0;i<player.stationCount;i+=126) {
                size_t n=MIN(126,player.stationCount-i);
                [enc setVertexBytes:player.stationFX+i*8 length:n*8*sizeof(float) atIndex:0];
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:n];
            }
            [enc setDepthBias:0 slopeScale:0 clamp:0];
            [enc setDepthStencilState:depth];
        }
    }
    if ((playing || replayCount) && (player.sentryCount[0] || player.sentryCount[1] || player.sentryCount[2] || player.sentryCount[3] || player.droppedCount || player.beaconCount || player.satchel[3] || player.mineCount || player.cameraCount || player.sensorCount[0] || player.sensorCount[1] || player.sensorCount[2])) {
        [enc setRenderPipelineState:dropPipeline];
        [enc setFragmentTexture:markerTexture atIndex:2];
        [enc setVertexBuffer:loader offset:0 atIndex:4];
        [enc setVertexBuffer:armourVertices[0] offset:0 atIndex:0];
        [enc setFragmentTexture:armourTextures[0] atIndex:0];
        [enc setFragmentTexture:weaponTiles atIndex:1];
        [enc setVertexBuffer:loader offset:0 atIndex:5];
        for (unsigned k=0; k<11; ++k) {
            unsigned count=k>=7 ? player.sentryCount[k-7] : k==6 ? player.beaconCount : k==5 ? (unsigned)player.satchel[3] : k==4 ? player.mineCount : k==3 ? player.cameraCount : player.sensorCount[k];
            if (!count) continue;
            if(k>=7) [enc setVertexBytes:player.sentryPose[k-7] length:sizeof(player.sentryPose[0]) atIndex:5];
            simd_float4 pivot={0,0,0,k>=7 ? 3.f : (k==2 || k==5) ? 2.f : 1.f};
            [enc setVertexBytes:(k>=7 ? player.sentries[k-7] : k==6 ? player.beacons : k==5 ? &player.satchel : k==4 ? player.mines : k==3 ? player.cameras : player.sensors[k]) length:count*sizeof(player.sensors[0][0]) atIndex:2];
            [enc setVertexBytes:&pivot length:sizeof(pivot) atIndex:3];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:armourCounts[0]+weaponStarts[12]+sensorModel[k][0]
                vertexCount:sensorModel[k][1] instanceCount:count];
        }
        for (unsigned i=0; i<player.droppedCount; ++i) {
            unsigned kind=player.dropKind[i];
            if (kind>=DropKinds || !dropRange[kind].length) continue;
            simd_float4 pose[2];
            memcpy(pose,player.drops[i],sizeof(pose[0]));
            pose[1]=(simd_float4){cosf(player.dropYaw[i]),sinf(player.dropYaw[i]),0,0};
            [enc setVertexBytes:pose length:sizeof(pose) atIndex:2];
            [enc setVertexBytes:&dropPivot[kind] length:sizeof(dropPivot[kind]) atIndex:3];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle
                vertexStart:dropRange[kind].location vertexCount:dropRange[kind].length];
        }
    }
    unsigned targets = showHitboxes ? 0 : player.targetCount;
    if ((playing || replayCount) && (targets || player.chase.pose.count)) {
        [enc setRenderPipelineState:armourPipeline];
        [enc setFragmentTexture:weaponTiles atIndex:1];
        [enc setFragmentTexture:markerTexture atIndex:2];
        simd_float4 params={markerTexture.width/self.bounds.size.width,markerTexture.height/self.bounds.size.height,
                            marker.minimum,marker.distance};
        for (unsigned i=0; i<targets+(player.chase.pose.count!=0); ++i) {
            BOOL local=i==targets;
            const float *body=local ? player.chase.body : player.targets[i];
            unsigned k = (unsigned)body[7];
            unsigned relation=local ? 0 : replayCount ? replayRelation[i] : (player.friendly & (1u<<i)) ? 2 : 1;
            // Enlarge the distant silhouettes, especially red over dark terrain.
            float magnification=relation==1 ? 1.8f : 1.4f;
            simd_float4 iconParams=params;
            iconParams.xy*=magnification;
            [enc setVertexBytes:&iconParams length:sizeof(iconParams) atIndex:8];
            [enc setVertexBytes:&markerHeads[k] length:sizeof(markerHeads[k]) atIndex:9];
            const uint8_t *color=marker.colors[relation==2];
            simd_float4 style={color[0]/255.f,color[1]/255.f,color[2]/255.f,marker.elevation};
            [enc setVertexBytes:&style length:sizeof(style) atIndex:7];
            [enc setVertexBuffer:armourVertices[k] offset:0 atIndex:0];
            [enc setVertexBytes:body length:sizeof(player.targets[i]) atIndex:2];
            simd_float4 clip=armourClips[k];
            NSUInteger offset=0;
            if (!local && player.travel[i]>=0) {
                offset=(NSUInteger)(clip.x*clip.y)*8*sizeof(float);
                clip=runClips[k];
                clip.w=player.travel[i];
            }
            if (local) {
                clip=(simd_float4){clip.x,1,1,0};
                [enc setVertexBytes:player.chase.pose.bones length:player.chase.pose.count*8*sizeof(float) atIndex:3];
            } else if (player.poses[i].count==(unsigned)clip.x) {
                // The simulation sampled these bones to place the projectile.
                clip=(simd_float4){clip.x,1,1,0};
                [enc setVertexBytes:player.poses[i].bones length:player.poses[i].count*8*sizeof(float) atIndex:3];
            } else {
                [enc setVertexBuffer:armourPoses[k] offset:offset atIndex:3];
            }
            [enc setVertexBytes:&clip length:sizeof(clip) atIndex:4];
            [enc setVertexBytes:player.launcherPoses[local?0:i+1] length:sizeof(player.launcherPoses[0]) atIndex:5];
            [enc setVertexBuffer:loader offset:0 atIndex:6];
            [enc setFragmentTexture:armourTextures[k] atIndex:0];
            const uint32_t *pack=packModel[local ? player.wornPack : player.targetPacks[i]];
            if (replayCount) {
                unsigned icon=relation && body[3]>0 ? 6 : 0;
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6-icon vertexCount:bodyCounts[k]+icon];
                if (body[3]>0) {
                    if (pack && pack[1]) [enc drawPrimitives:MTLPrimitiveTypeTriangle
                        vertexStart:6+armourCounts[k]+weaponStarts[12]+pack[0] vertexCount:pack[1]];
                    unsigned slot=player.targetWeapons[i]-1;
                    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6+armourCounts[k]+weaponStarts[slot]
                           vertexCount:weaponStarts[slot+1]-weaponStarts[slot]];
                }
                continue;
            }
            if ((local && player.health<=0) || (!local && body[3]<=0)) {
                // Action thread only. The weapon, pack and marker went away at death.
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6 vertexCount:bodyCounts[k]];
                continue;
            }
            if (local) {
                if (player.cloaked) [enc setRenderPipelineState:cloakedArmour];
                // Skip the six marker vertices and the practice target's weapon.
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6 vertexCount:bodyCounts[k]];
                unsigned slot=player.weapon;
                if (!player.unarmed) [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6+armourCounts[k]+weaponStarts[slot]
                       vertexCount:weaponStarts[slot+1]-weaponStarts[slot]];
                const LoadoutInfo *kit=&menu.items[player.activeLoadout];
                if (!pack && !player.activeRepair && !kit->packKind) pack=kit->pack;
            } else {
                BOOL disarmed=player.disarmed & (1u<<i) ? YES : NO;
                unsigned selected=player.targetWeapons[i];
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:((disarmed || selected) ? bodyCounts[k] : armourCounts[k])+6];
                if (selected && !disarmed) {
                    unsigned slot=selected-1;
                    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6+armourCounts[k]+weaponStarts[slot]
                           vertexCount:weaponStarts[slot+1]-weaponStarts[slot]];
                }
            }
            if (pack && pack[1]) [enc drawPrimitives:MTLPrimitiveTypeTriangle
                    vertexStart:6+armourCounts[k]+weaponStarts[12]+pack[0] vertexCount:pack[1]];
        }
    }
    // Composite over opaque world objects and actors, before first-person effects.
    if (fieldPipeline && !hideBuildings) {
        [enc setRenderPipelineState:fieldPipeline];
        [enc setDepthStencilState:effectDepth];
        [enc setVertexBytes:&camera length:sizeof(camera) atIndex:1];
        [enc setFragmentBytes:&camera length:sizeof(camera) atIndex:1];
        [enc setFragmentTexture:fieldTiles atIndex:6];
        uint32_t down=power.x | player.disabledGenerators;
        float now=camera.options.x, dt=now-fieldClock;
        simd_float4 *boxes=fieldBoxes.mutableBytes;
        for (NSUInteger i=0;i<fieldBoxes.length/sizeof(simd_float4);i+=8) {
            simd_float4 *box=boxes+i;
            unsigned mask=(unsigned)box[0].w;
            float target=mask && !(mask & ~down) ? box[2].w : box[1].w;
            float step=dt/box[3].w;
            if (fieldClock<0 || dt<0 || dt>box[3].w) box[7].z=target;
            else box[7].z+=fminf(step,fmaxf(-step,target-box[7].z));
            if (!box[7].z && !box[5].w) continue;
            [enc setVertexBytes:box length:8*sizeof(simd_float4) atIndex:0];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:36];
        }
        fieldClock=now;
        [enc setDepthStencilState:depth];
    }
    if (playing && showHitboxes && player.targetCount) {
        [enc setRenderPipelineState:practicePipeline];
        [enc setVertexBytes:player.targets length:sizeof(player.targets) atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:36 instanceCount:player.targetCount];
    }
}

// Reject the river only when its entire rectangle lies outside a view plane.
- (BOOL)waterInView:(simd_float4)water extent:(simd_float4)extent {
    unsigned outside = 31;
    for (int i = 0; i < 4; ++i) {
        simd_float3 p = water.xyz;
        if (i & 1) p.x += extent.x;
        if (i & 2) p.y += extent.y;
        simd_float3 d = p - frame.eyeAspect.xyz;
        float z = simd_dot(d,frame.forward.xyz);
        float x = simd_dot(d,frame.right.xyz)*frame.forward.w/frame.eyeAspect.w;
        float y = simd_dot(d,frame.up.xyz)*frame.forward.w;
        outside &= (z < 0.15f) | ((x < -z)<<1) | ((x > z)<<2) | ((y < -z)<<3) | ((y > z)<<4);
    }
    return outside == 0;
}

// Render the mirrored camera at half resolution. Allocate only on size changes.
- (BOOL)drawReflection:(id<MTLCommandBuffer>)cmd height:(float)surfaceZ {
    NSUInteger width = MAX(1, (NSUInteger)self.drawableSize.width/2);
    NSUInteger height = MAX(1, (NSUInteger)self.drawableSize.height/2);
    id<MTLTexture> old = mirrorPass.colorAttachments[0].texture;
    if (!old || width != old.width || height != old.height) {
        MTLTextureDescriptor *desc = [MTLTextureDescriptor
            texture2DDescriptorWithPixelFormat:self.colorPixelFormat width:width height:height mipmapped:NO];
        desc.storageMode = MTLStorageModePrivate;
        desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        id<MTLTexture> color = [self.device newTextureWithDescriptor:desc];
        desc.pixelFormat = self.depthStencilPixelFormat;
        desc.usage = MTLTextureUsageRenderTarget;
        id<MTLTexture> z = [self.device newTextureWithDescriptor:desc];
        if (!color || !z) return NO;
        mirrorPass = [MTLRenderPassDescriptor renderPassDescriptor];
        mirrorPass.colorAttachments[0].texture = color;
        mirrorPass.colorAttachments[0].loadAction = MTLLoadActionDontCare;
        mirrorPass.colorAttachments[0].storeAction = MTLStoreActionStore;
        mirrorPass.depthAttachment.texture = z;
        mirrorPass.depthAttachment.loadAction = MTLLoadActionClear;
        mirrorPass.depthAttachment.clearDepth = 1;
        mirrorPass.depthAttachment.storeAction = MTLStoreActionDontCare;
    }
    Frame mirrored = frame;
    mirrored.environment.water.z=surfaceZ;
    mirrored.eyeAspect.z = 2*surfaceZ - frame.eyeAspect.z;
    mirrored.up.z *= -1;
    mirrored.forward.z *= -1;
    mirrored.options.z = 1;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:mirrorPass];
    if (!enc) return NO;
    [self drawScene:enc camera:mirrored];
    [enc endEncoding];
    return YES;
}

- (void)drawPlayer:(id<MTLRenderCommandEncoder>)enc underwater:(BOOL)underwater {
    Wave wave=wavesByMedium[underwater ? 1 : 0];
    float effects[40+12+1][8];
    simd_float4 live[2][32], waves[8];
    float segments[51][8];
    unsigned segmentCount=0;
    unsigned waveCount=0;
    unsigned count=0, shells[2]={0}, missiles[3]={0};
    float flights[3][32][8];
    for (unsigned i=0;i<player.handCount;i++) {
        if ((player.handItems[i][3]>0)!=underwater) continue;
        memcpy(flights[2][missiles[2]++], player.handItems[i], sizeof(flights[0][0]));
    }
    for (int i=0;i<40;i++) {
        const float *shot=player.effects[i];
        if (i<32 && player.tracers[i][3]>0)
            memcpy(segments[segmentCount++],player.tracers[i],sizeof(segments[0]));
        if (i<32 && (shot[7]==1 || shot[7]==5)) continue;
        // Both grenade explosions consist entirely of particle emitters.
        if (i>=32 && shot[7]==2) continue;
        BOOL wetImpact=i>=32 && shot[7]==3 && shot[3]<0 && shot[5]>0;

        // Mortar impacts use the script depth tolerance. Other effects use the surface.
        BOOL submerged=(i<32 || shot[7]!=3) && waterPipeline &&
            submergedPoint(&frame.environment,shot);
        if ((wetImpact || submerged)!=underwater) continue;
        if (i<32 && shot[3]>0 && shot[7]==9) {
            unsigned phase=shot[3]<=missileRelease;
            memcpy(flights[phase][missiles[phase]++],shot,sizeof(flights[0][0]));
        } else if (i<32 && shot[3]>0 && (shot[7]==2 || shot[7]==3)) {
            unsigned k=(unsigned)shot[7]-2;
            live[k][shells[k]++]=(simd_float4){shot[0],shot[1],shot[2],(grenadeLife-shot[3])/spinDuration[k]};
        } else if (shot[3]!=0) {
            if (i>=32 && shot[7]==3 && shot[3]<0) {
                float age=shot[4]+shot[3];
                if (age>=0 && age<wave.life)
                    waves[waveCount++]=(simd_float4){shot[0],shot[1],shot[2],age};
            }
            memcpy(effects[count],shot,sizeof(effects[0]));
            // Effect IDs four and five are reserved for muzzle flashes.
            if (shot[7]==9) effects[count][7]=10;
            if (shot[7]==4 || shot[7]==5) effects[count][7]=shot[7]+4;
            count++;
        }
    }
    [enc setDepthStencilState:depth];
    for (int k=0;k<3;k++) {
        if (missiles[k]) {
            [enc setRenderPipelineState:missilePipeline];
            [enc setFragmentTexture:missileTiles atIndex:0];
            [enc setVertexBuffer:missileMesh offset:0 atIndex:0];
            [enc setVertexBytes:flights[k] length:missiles[k]*sizeof(flights[0][0]) atIndex:2];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:missileStarts[k] vertexCount:missileStarts[k+1]-missileStarts[k] instanceCount:missiles[k]];
        }
        if (k>=2 || !shells[k]) continue;
        [enc setFragmentTexture:grenadeTiles[k] atIndex:0];
        [enc setRenderPipelineState:grenadePipeline];
        [enc setVertexBuffer:grenadeMesh[k] offset:0 atIndex:0];
        [enc setVertexBytes:live[k] length:shells[k]*sizeof(simd_float4) atIndex:2];
        [enc setVertexBuffer:grenadeSpin[k] offset:0 atIndex:3];
        [enc setVertexBytes:&spinKeys[k] length:sizeof(unsigned) atIndex:4];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:grenadeCount[k] instanceCount:shells[k]];
    }
    if (player.fragmentCount && !hideBuildings) {
        unsigned wet=underwater ? 1 : 0;
        [enc setRenderPipelineState:casingPipeline];
        [enc setVertexBuffer:debrisMesh offset:0 atIndex:0];
        [enc setFragmentTexture:debrisTiles atIndex:0];
        [enc setFragmentBytes:&wet length:sizeof(wet) atIndex:2];
        for (size_t i=0;i+debrisPieces<=player.fragmentCount;i+=debrisPieces) {
            [enc setVertexBytes:player.fragments+i*12 length:debrisPieces*12*sizeof(float) atIndex:2];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:debrisVertexCount];
        }
    }
    if (player.casingCount) {
        unsigned wet=underwater ? 1 : 0;
        [enc setRenderPipelineState:casingPipeline];
        [enc setVertexBuffer:casingMesh offset:0 atIndex:0];
        [enc setFragmentTexture:casingTiles atIndex:0];
        [enc setFragmentBytes:&wet length:sizeof(wet) atIndex:2];
        for (size_t i=0;i<player.casingCount;i+=64) {
            size_t n=MIN(64,player.casingCount-i);
            [enc setVertexBytes:player.casingInstances+i*12 length:n*12*sizeof(float) atIndex:2];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:casingVertexCount instanceCount:n];
        }
    }
    [enc setDepthStencilState:effectDepth];
    const unsigned runners = showHitboxes ? 0 : player.targetCount;
    for (unsigned n=0;n<=runners;n++) for (int i=0; i<2; i++) {
        const float (*jet)[4]=n ? player.targetJets[n-1][i] : player.chase.jets[i];
        unsigned particles=(unsigned)jet[0][3];
        if (!particles) continue;
        unsigned wet=underwater;
        [enc setRenderPipelineState:jetPipeline];
        [enc setVertexBytes:jet length:sizeof(player.chase.jets[i]) atIndex:2];
        [enc setFragmentTexture:weaponTiles atIndex:0];
        [enc setFragmentBytes:&wet length:sizeof(wet) atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:particles+1];
    }
    for (unsigned i=32;i<sizeof(player.tracers)/sizeof(player.tracers[0]);++i)
        if (player.tracers[i][3]>0)
            memcpy(segments[segmentCount++],player.tracers[i],sizeof(segments[0]));
    if (segmentCount) {
        for (NSUInteger i=0;i<sizeof(tracer)/sizeof(tracer[0]);++i)
            tracer[i].viewportHeight=(float)self.drawableSize.height;
        tracer[5].renderCross=player.targetRange>=0;
        unsigned wet=underwater ? 1 : 0;
        [enc setRenderPipelineState:tracerPipeline];
        [enc setVertexBytes:segments length:segmentCount*sizeof(segments[0]) atIndex:2];
        [enc setVertexBytes:&tracer length:sizeof(tracer) atIndex:3];
        [enc setFragmentBytes:&wet length:sizeof(wet) atIndex:2];
        [enc setFragmentTexture:tracerTiles atIndex:0];
        // A flare uses one core billboard plus numFlares radial sprites.
        unsigned first=0;
        while (first<segmentCount) {
            unsigned style=(unsigned)segments[first][7];
            BOOL flare=style==7 || style==9 || style==11;
            unsigned end=first+1;
            while (end<segmentCount && segments[end][7]==style) ++end;
            unsigned vertices=flare ? 6*(1+tracer[style].renderCross) : 12;
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:vertices
                  instanceCount:end-first baseInstance:first];
            first=end;
        }
    }
    for (int pass=0;pass<3;pass++) {
        if (pass==2) {
            wave=wavesByMedium[3];
            waveCount=player.turretCount;
            wave.underwater=underwater;
        } else if (pass) {
            wave=wavesByMedium[2];
            waveCount=player.concussionCount;
            wave.underwater=underwater;
        }
        if (!waveCount) continue;
        [enc setRenderPipelineState:wavePipeline];
        [enc setVertexBuffer:samples offset:0 atIndex:0];
        [enc setVertexBytes:(pass==2 ? (const void *)player.turretWaves : pass ? (const void *)player.concussionWaves : (const void *)waves) length:waveCount*sizeof(simd_float4) atIndex:2];
        [enc setVertexBytes:&wave length:sizeof(wave) atIndex:3];
        [enc setVertexBuffer:holes offset:0 atIndex:4];
        [enc setFragmentBuffer:holes offset:0 atIndex:0];
        [enc setFragmentTexture:grenadeTiles[1] atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:(wave.geometry==2 ? 12 : 6)*wave.segments*wave.rows instanceCount:waveCount];
    }
    // Batch order matches updatePlayer. Layers are local to each shell's texture array.
    const struct Batch {
        __unsafe_unretained id<MTLRenderPipelineState> pipeline;
        unsigned shell, layer;
        BOOL submerged;
    } batches[]={
        {smokePipeline,0,1,NO}, {smokePipeline,1,1,NO}, // flight
        {smokePipeline,1,1,NO}, {crescentPipeline,1,4,NO}, // mortar
        {bubblePipeline,1,5,YES}, {crescentPipeline,1,4,YES},
        {grenadeBurstPipeline,0,1,YES}, {grenadeBurstPipeline,0,2,YES}, // submerged grenade
        {grenadeBurstPipeline,0,3,YES}, {grenadeBurstPipeline,0,4,YES},
        {smokePipeline,0,1,NO}, {smokePipeline,0,2,NO}, // land grenade
        {smokePipeline,0,1,NO}, {grenadeBurstPipeline,0,5,NO},
        {decalPipeline,0,7,NO}, {smokePipeline,0,1,NO}, {grenadeBurstPipeline,0,6,NO}, // bullet
        {decalPipeline,0,7,YES}, {smokePipeline,0,1,YES}, {grenadeBurstPipeline,0,6,YES},
        {bubblePipeline,1,5,YES}, {dropletPipeline,1,6,NO}, // water entry per weapon
        {splashPipeline,1,7,NO}, {smokePipeline,0,1,NO}
    };
    const struct Batch missileTrails[]={{smokePipeline,0,1,NO},{grenadeBurstPipeline,0,1,NO},{smokePipeline,0,1,NO},{grenadeBurstPipeline,0,13,NO},
        {smokePipeline,0,14,NO},{grenadeBurstPipeline,0,15,NO},
        {smokePipeline,0,16,YES},{grenadeBurstPipeline,0,17,YES},{bubblePipeline,0,18,YES},
        {grenadeBurstPipeline,0,19,NO},{grenadeBurstPipeline,0,20,NO},
        {smokePipeline,0,21,NO},{smokePipeline,0,21,YES},
        {grenadeBurstPipeline,0,22,NO},{grenadeBurstPipeline,0,22,YES},
        {grenadeBurstPipeline,0,1,NO},{grenadeBurstPipeline,0,1,NO}}; // Nexus cap and denial
    _Static_assert(52 + sizeof(missileTrails)/sizeof(*missileTrails) == sizeof(player.smoke)/sizeof(*player.smoke), "particle batches");
    const struct Batch rifleSpray={dropletPipeline,0,1,NO};
    for (unsigned k=0;k<sizeof(player.smoke)/sizeof(player.smoke[0]);k++) {
        if (!player.smokeCount[k]) continue;
        const struct Batch *batch=k>=52 ? &missileTrails[k-52] : k==20+6*4+1 ? &rifleSpray : &batches[k<20 ? k : 20+(k-20)%4];
        if (batch->submerged!=underwater) continue;
        [enc setFragmentTexture:grenadeTiles[batch->shell] atIndex:0];
        [enc setRenderPipelineState:batch->pipeline];
        [enc setFragmentBytes:&batch->layer length:sizeof(batch->layer) atIndex:2];
        // Player spray originates at our feet and needs a closer fade than weapon smoke.
        float fadeScale=k>=48 && k<52 ? 0.25f : 1.f;
        [enc setVertexBytes:&fadeScale length:sizeof(fadeScale) atIndex:3];
        NSUInteger vertices=batch->pipeline==splashPipeline ? 6*(NSUInteger)player.smoke[k][10] : 6;
        // Copy in batches smaller than Metal's 4K inline data limit.
        for (size_t i=0;i<player.smokeCount[k];i+=64) {
            size_t n=MIN(64,player.smokeCount[k]-i);
            [enc setVertexBytes:player.smoke[k]+12*i length:n*12*sizeof(float) atIndex:2];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:vertices instanceCount:n];
        }
    }
    [enc setFragmentTexture:weaponTiles atIndex:0];
    [enc setRenderPipelineState:effectPipeline];
    for (unsigned i=0;!underwater && i<player.targetCount;i++) {
        if (player.muzzles[i][3]>0)
            memcpy(effects[count++],player.muzzles[i],sizeof(effects[0]));
    }
    if (!underwater && player.chase.pose.count && player.flashStrength>0) {
        const float *p=player.chase.beam[0];
        float flash[8]={p[0],p[1],p[2],player.flashStrength,player.weapon,0,0,4};
        memcpy(effects[count++],flash,sizeof(flash));
    }
    if (count) {
        [enc setVertexBytes:effects length:count*sizeof(effects[0]) atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:count];
    }
    for (unsigned i=0; !underwater && i<player.targetCount; i++) {
        const float *beamEnds=player.targetRepairs[i];
        if (!beamEnds[3]) continue;
        simd_float3 start=simd_make_float3(beamEnds[0],beamEnds[1],beamEnds[2]);
        simd_float3 end=simd_make_float3(beamEnds[4],beamEnds[5],beamEnds[6]);
        if (simd_dot(start-frame.eyeAspect.xyz,frame.forward.xyz)<=0 ||
            simd_dot(end-frame.eyeAspect.xyz,frame.forward.xyz)<=0) continue;
        simd_float4 beam={0,beamEnds[7],0,0};
        [enc setDepthStencilState:effectDepth];
        [enc setRenderPipelineState:repairPipeline];
        [enc setVertexBytes:&beam length:sizeof(beam) atIndex:2];
        [enc setVertexBytes:repairParams length:sizeof(repairParams) atIndex:3];
        [enc setVertexBytes:beamEnds length:sizeof(player.targetRepairs[i]) atIndex:4];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:(NSUInteger)repairParams[5]+2];
    }
    if (underwater || player.health<=0 || player.remote || player.pilot || player.unarmed) return;
    unsigned slot=player.weapon;
    simd_float4 gun = {player.cooldown,player.ammo,player.grounded ? player.speed : 0,
                       fmax(0,1-4*(CACurrentMediaTime()-equippedAt))};
    if (slot==4) gun.xy=(simd_float2){player.repairMotion[0],player.repairMotion[1]};
    if (slot==3) gun.xy=(simd_float2){player.mortarPhases[0],player.mortarPhases[1]};
    if (!player.chase.pose.count) {
        [enc setDepthStencilState:depth];
        [enc setRenderPipelineState:player.cloaked ? cloakedWeapon : launcherPipeline];
        [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:1];
        [enc setVertexBuffer:launcher offset:0 atIndex:0];
        [enc setVertexBytes:&gun length:sizeof(gun) atIndex:2];
        [enc setVertexBytes:player.launcherPoses[0] length:sizeof(player.launcherPoses[0]) atIndex:4];
        [enc setVertexBuffer:loader offset:0 atIndex:5];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:weaponStarts[slot]
               vertexCount:weaponStarts[slot+1]-weaponStarts[slot]];
    }
    if (slot==4 && player.repairTarget>0) {
        [enc setDepthStencilState:effectDepth];
        [enc setRenderPipelineState:repairPipeline];
        gun.y=player.repairDistance;
        [enc setVertexBytes:&gun length:sizeof(gun) atIndex:2];
        [enc setVertexBytes:repairParams length:sizeof(repairParams) atIndex:3];
        [enc setVertexBytes:player.chase.beam length:sizeof(player.chase.beam) atIndex:4];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:(NSUInteger)repairParams[5]+2];
    }
    if (!player.chase.pose.count && player.flashStrength>0) {
        float flash[8] = {gun.x,gun.z,gun.w,player.flashStrength,0,0,0,5};
        [enc setDepthStencilState:effectDepth];
        [enc setRenderPipelineState:effectPipeline];
        [enc setVertexBytes:&flash length:sizeof(flash) atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
    }
}
// The Rust track has one sample per move. Interpolate at display refresh rate.
- (float)advanceReplay:(double)dt {
    if (!replayPaused) replayTime=fmin(replayTime+dt,replayEnd);
    if (replayTime>=replayEnd && !replayPaused) {
        replayPaused=YES;
        replaySecond=-1;
    }
    if (!replayTitle) replayTitle=self.window.title;
    if (replaySecond!=(int)replayTime && replayTitle) {
        replaySecond=(int)replayTime;
        int end=(int)replayEnd;
        self.window.title=[NSString stringWithFormat:@"%@  •  %d:%02d / %d:%02d  %@  |  V voice · Space pause/play · ←/→ 5s · N next shot · F FPS cap · R restart · Esc exit",
            replayTitle,replaySecond/60,replaySecond%60,end/60,end%60,replayPaused ? @"Paused" : @""];
    }
    double tick=replayTime/replayStep;
    size_t i=MIN((size_t)tick,replayCount-1);
    const float *a=replay+i*7, *b=i+1<replayCount ? a+7 : a;
    simd_float3 p={a[0],a[1],a[2]+replayHeight*a[6]};
    simd_float3 q={b[0],b[1],b[2]+replayHeight*b[6]};
    float t=simd_distance_squared(p,q)<400 && a[6]==b[6] ? tick-i : 0;
    eye=p+(q-p)*t;
    yaw=a[3]+remainderf(b[3]-a[3],2*M_PI)*t;
    pitch=a[4]+(b[4]-a[4])*t;
    float fov=a[5]+(b[5]-a[5])*t;
    ReplayActor remoteActors[12]={0};
    ReplayWeapon weapon={0};
    ReplayStation station={0};
    player.viewportWidth=(unsigned)NSWidth(self.bounds);
    player.chatAction=chatAction;
    chatAction=0;
    player.targetCount=actors(simulation,recording,tick,remoteActors,&weapon,&station,&player);
    [overlay updateReplayHUD:&player];
    player.aimPixels=NULL;
    player.chatPixels=NULL;
    memcpy(player.stationPose,station.pose,sizeof(station.pose));
    player.stationFX=station.fx;
    player.stationCount=station.count;
    BOOL continuous=tick>=lastReplayTick && tick-lastReplayTick<4;
    BOOL newTick=continuous && !replayPaused && floor(tick)!=floor(lastReplayTick);
    if (!continuous || (replayPaused && !replaySilent)) {
        [overlay silence];
        [radio stopRecordingVoices];
        memset(remoteReport,0,sizeof(remoteReport));
    }
    replaySilent=replayPaused;
    player.health=a[6];
    if (!replayPaused) {
        ReplayMix mix={.previous=continuous ? (size_t)lastReplayTick : i};
        player.eye[0]=eye.x; player.eye[1]=eye.y; player.eye[2]=eye.z;
        float elapsed=continuous ? (tick-lastReplayTick)*replayStep : -1;
        BOOL ski=replayAudio(simulation,recording,tick,elapsed,yaw,&player,&mix);
        for (unsigned n=0;n<8 && mix.calls[n].len;n++) [radio recorded:mix.calls[n]];
        // Spectators still hear the world, but have no body sounds.
        [overlay environment:&player active:YES];
        [overlay movementAudio:&player skiing:ski time:replayTime];
        for (unsigned k=0;k<5;k++) {
            ReplayReport cue=mix.deploy[k];
            if (!cue.event) continue;
            if (k<3) [overlay fieldSound:FieldDeploy+k gain:cue.gain pan:cue.pan];
            else [overlay turretShot:cue.event gain:cue.gain pan:cue.pan];
        }
        for (unsigned n=0;n<8 && mix.messages[n].len;n++)
            [overlay ctfAudio:mix.messages[n].bytes length:mix.messages[n].len gain:1 pan:0];
        if (newTick && mix.step.event) [overlay remoteStep:mix.step.event gain:mix.step.gain pan:mix.step.pan];
        [overlay projectiles:weapon.gain pan:weapon.pan trigger:newTick];
        if (continuous && station.sound && !player.stationActivated) [overlay play:StationActivate];
        for (unsigned slot=0;slot<12;slot++) {
            ReplayReport shot=mix.shots[slot];
            if (shot.event<=remoteReport[slot]) continue;
            remoteReport[slot]=shot.event;
            if (continuous) [overlay remoteShot:slot gain:shot.gain pan:shot.pan];
        }
    }
    if (continuous && !replayPaused && weapon.switchEvent && weapon.switchEvent!=switchEvent)
        [overlay replayShot:weapon.switchSound];
    switchEvent=weapon.switchEvent;
    if (newTick && player.generatorGain>0)
        [overlay generatorBlast:player.generatorGain pan:player.generatorPan];
    player.stationActivated=station.sound;
    nextShot=weapon.nextShot;
    if (!replayPaused && weapon.sound && weapon.sound!=shotSound) [overlay replayShot:weapon.sound];
    shotSound=weapon.sound;
    player.flashStrength=weapon.flash;
    player.cooldown=weapon.cooldown;
    [overlay repairAudio:continuous && !replayPaused && weapon.slot==4 && player.weapon!=4
               usingTool:!replayPaused && weapon.repair[2]>0 && !station.unarmed];
    player.weapon=weapon.slot;
    memcpy(player.repairMotion,weapon.repair,sizeof(player.repairMotion));
    player.repairDistance=weapon.repair[2];
    player.repairTarget=player.repairDistance>0;
    memcpy(player.mortarPhases,weapon.mortar,sizeof(weapon.mortar));
    memcpy(player.tracers,weapon.tracers,sizeof(weapon.tracers));
    memcpy(player.launcherPoses[0],weapon.pose,sizeof(weapon.pose));
    memcpy(player.effects,weapon.effects,sizeof(weapon.effects));
    lastReplayTick=tick;
    player.unarmed=fov<80 || station.unarmed;
    for (unsigned n=0;n<player.targetCount;n++) {
        const float *p=remoteActors[n].motion;
        const ReplayActor *actor=&remoteActors[n];
        replayRelation[n]=actor->relation;
        unsigned slot=actor->slot;
        player.targetPacks[n]=actor->pack;
        player.targetWeapons[n]=slot+1;
        memcpy(player.launcherPoses[n+1],remoteActors[n].launcher,sizeof(remoteActors[n].launcher));
        float c=cosf(p[3]),s=sinf(p[3]);
        float body[12]={p[0],p[1],p[2]+actor->height,1,0,0,actor->height,actor->armour,0,c,-s,0};
        if (actor->death.count) body[3]=0;
        memcpy(player.targets[n],body,sizeof(body));
        player.travel[n]=p[4];
        float flash[8]={p[0]+s,p[1]+c,p[2]+actor->height,p[5],remoteActors[n].slot,0,0,4};
        memcpy(player.muzzles[n],flash,sizeof(flash));
    }
    return fov;
}
- (void)drawRect:(NSRect)rect {
    if (!pipeline || !self.drawableSize.height) return;
    double now = CACurrentMediaTime();
    float dt = previous ? fmin(now-previous,0.1) : 0;
    previous = now;
    float replayFov=replayCount ? [self advanceReplay:dt] : 0;
    simd_float3 right = {cosf(yaw),-sinf(yaw),0};
    simd_float3 forward = {sinf(yaw)*cosf(pitch),cosf(yaw)*cosf(pitch),sinf(pitch)};
    if (playing) {
        if (!pairedCTF && self.window.isKeyWindow) [self advancePlayer:dt action:0];
    } else if (!replayCount) {
        simd_float3 motion = forward * ([keys containsObject:@"w"]-[keys containsObject:@"s"])
                           + right * ([keys containsObject:@"d"]-[keys containsObject:@"a"]);
        motion.z += [keys containsObject:@"e"]-[keys containsObject:@"q"];
        eye += motion * (dt * (fast ? 300.f : 85.f) / fmaxf(1,simd_length(motion)));
    }
    simd_float3 camera=eye;
    if (playing && player.pilot) {
        float heading=player.pilotLook[0], elevation=player.pilotLook[1];
        right=(simd_float3){player.pilotRight[0],player.pilotRight[1],player.pilotRight[2]};
        forward=(simd_float3){sinf(heading)*cosf(elevation),cosf(heading)*cosf(elevation),sinf(elevation)};
    } else if (playing && player.remote) {
        const float *p=player.remoteView;
        camera=(simd_float3){p[0],p[1],p[2]};
        right=(simd_float3){cosf(p[3]),-sinf(p[3]),0};
        forward=(simd_float3){sinf(p[3])*cosf(p[4]),cosf(p[3])*cosf(p[4]),sinf(p[4])};
    } else if (playing && player.chase.pose.count) {
        const float *p=player.chase.camera;
        camera=(simd_float3){p[0],p[1],p[2]};
        float angle=pitch-player.chase.tilt;
        forward=(simd_float3){sinf(yaw)*cosf(angle),cosf(yaw)*cosf(angle),sinf(angle)};
    }
    frame.eyeAspect = simd_make_float4(camera,self.drawableSize.width/self.drawableSize.height);
    // The camera lens sits close to its mounting surface. Keep the wide
    // near plane on this side of the wall when looking along it.
    frame.right = simd_make_float4(right,playing && player.remote ? 0.018f : 0.15f);
    frame.up = simd_make_float4(simd_cross(right,forward),0);
    frame.forward = simd_make_float4(forward,playing && player.chase.pose.count ? chaseScale : eyeScale);
    // Torque camera FOV is treated as horizontal for the offline viewer.
    if (replayCount) frame.forward.w=frame.eyeAspect.w/tanf(replayFov*M_PI/360.);
    if (playing && player.remote) frame.forward.w=frame.eyeAspect.w/tanf(player.remoteView[5]*M_PI/360.);
    frame.options = (simd_float4){replayCount ? replayTime : now-startTime, overview ? 1.f : 0.f, 0, player.weapon};
    if (playing || replayCount) [overlay projectObjectives:&frame];
    [self projectLandmarks];
    MTLRenderPassDescriptor *pass = self.currentRenderPassDescriptor;
    if (!pass) return;
    id<MTLCommandBuffer> cmd = [queue commandBuffer];
    // Keep one half-resolution reflection pass. Other visible planes
    // use the mission environment map unless they share this elevation.
    unsigned visible=0;
    float nearest=INFINITY, mirrorHeight=0;
    for (unsigned i=0;waterPipeline && i<10;i++) {
        simd_float4 water=i ? frame.environment.pools[i-1][0] : frame.environment.water;
        simd_float4 extent=i ? frame.environment.pools[i-1][1] : frame.environment.extent;
        if (!extent.x) break;
        if (![self waterInView:water extent:extent]) continue;
        visible |= 1u<<i;
        simd_float3 point=water.xyz;
        point.xy=simd_clamp(frame.eyeAspect.xy,water.xy,water.xy+extent.xy);
        float distance=simd_distance_squared(point,frame.eyeAspect.xyz);
        if (distance<nearest) { nearest=distance; mirrorHeight=water.z; }
    }
    BOOL reflectWater=visible && [self drawReflection:cmd height:mirrorHeight];
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:pass];
    [self drawScene:enc camera:frame];
    // Blend the river over submerged effects before it writes depth.
    if (playing && waterPipeline) [self drawPlayer:enc underwater:YES];
    if (reflectWater) {
        [enc setDepthStencilState:depth];
        [enc setRenderPipelineState:waterPipeline];
        // Armour draws can replace the sky array at slot 1.
        [enc setFragmentTexture:skyTiles atIndex:1];
        [enc setFragmentTexture:mirrorPass.colorAttachments[0].texture atIndex:2];
        for (unsigned i=0;i<10;i++) {
            if (!(visible & (1u<<i))) continue;
            Frame surface=frame;
            if (i) {
                surface.environment.water=frame.environment.pools[i-1][0];
                surface.environment.extent=frame.environment.pools[i-1][1];
            }
            unsigned useMirror=surface.environment.water.z==mirrorHeight;
            [enc setVertexBytes:&surface length:sizeof(surface) atIndex:1];
            [enc setFragmentBytes:&surface length:sizeof(surface) atIndex:1];
            [enc setFragmentBytes:&useMirror length:sizeof(useMirror) atIndex:2];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
        }
        [enc setVertexBytes:&frame length:sizeof(frame) atIndex:1];
        [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:1];
    }
    if (rainCount) {
        [enc setDepthStencilState:effectDepth];
        [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:1];
        [enc setVertexBuffer:samples offset:0 atIndex:0];
        [enc setVertexBuffer:holes offset:0 atIndex:4];
        [enc setVertexBytes:&frame length:sizeof(frame) atIndex:1];
        [enc setVertexBytes:rainParams length:sizeof(rainParams) atIndex:2];
        [enc setVertexBuffer:roofs offset:0 atIndex:3];
        if (rainParams[3].w == 0) {
            [enc setRenderPipelineState:rainHitPipeline];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:rainCount];
        }
        [enc setRenderPipelineState:rainPipeline];
        [enc setFragmentTexture:rainTexture atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:rainCount];
    }
    if (playing || replayCount) [self drawPlayer:enc underwater:NO];
    [enc endEncoding];
    id<CAMetalDrawable> drawable = self.currentDrawable;
    __weak Landscape *weakView = self;
    NSUInteger generation = timingGeneration;
    if (benchmarkTimer) {
        // The compositor may skip frames. Count completed renders in this mode.
        [cmd addCompletedHandler:^(id<MTLCommandBuffer> buffer) {
            if (buffer.status != MTLCommandBufferStatusCompleted) return;
            double end = buffer.GPUEndTime;
            double duration = end - buffer.GPUStartTime;
            dispatch_async(dispatch_get_main_queue(), ^{
                [weakView recordFrame:end duration:duration generation:generation];
            });
        }];
    } else {
        [drawable addPresentedHandler:^(id<MTLDrawable> frameDrawable) {
            double time = frameDrawable.presentedTime;
            dispatch_async(dispatch_get_main_queue(), ^{
                [weakView recordFrame:time duration:0 generation:generation];
            });
        }];
    }
    [cmd presentDrawable:drawable];
    [cmd commit];
}
@end

// During relative look the cursor is hidden. Route button edges to the
// game regardless of which subview AppKit would normally hit-test.
@interface GameWindow : NSWindow
@end
@implementation GameWindow
- (void)sendEvent:(NSEvent *)event {
    Landscape *game = (Landscape *)self.contentView;
    if (self.isKeyWindow && [game isKindOfClass:Landscape.class] && game.capturesButtons) {
        switch (event.type) {
            case NSEventTypeLeftMouseDown: [game mouseDown:event]; return;
            case NSEventTypeLeftMouseUp: [game mouseUp:event]; return;
            case NSEventTypeRightMouseDown: [game rightMouseDown:event]; return;
            case NSEventTypeRightMouseUp: [game rightMouseUp:event]; return;
            default: break;
        }
    }
    [super sendEvent:event];
}
@end

int show_terrain(const Buildings *mesh, const float *heights, const unsigned char *blend, const unsigned char *pixels, size_t tileCount,
                 const float *xyz, size_t count, const float *origin, float spacing,
                 const char *shader, const char *title) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return 1;
        NSRect rect = NSMakeRect(0,0,1100,720);
        Landscape *view = [[Landscape alloc] initWithFrame:rect device:device];
        if (![view prepare:heights weights:blend tiles:pixels tileCount:tileCount origin:origin spacing:spacing mesh:mesh source:@(shader)]) return 2;
        [view setLandmarks:xyz count:count];
        [view installFPSCounter];
        NSWindow *window = [[GameWindow alloc] initWithContentRect:rect
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                      NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable
            backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.contentView = view;
        window.delegate = view;
        window.acceptsMouseMovedEvents = YES;
        window.title = @(title);
        [window center];
        if (mesh->startCTF>=2) {
            NSRect screen=window.screen.visibleFrame;
            NSPoint origin=window.frame.origin;
            origin.x=mesh->startCTF==2 ? NSMinX(screen) : fmax(NSMinX(screen),NSMaxX(screen)-window.frame.size.width);
            [window setFrameOrigin:origin];
        }
        [window makeKeyAndOrderFront:nil];
        [window makeFirstResponder:view];
        [NSApp activate];
        if (mesh->startCTF) [view advancePlayer:0 action:0];
        [view startPairedClock];
        [NSApp run];
    }
    return 0;
}

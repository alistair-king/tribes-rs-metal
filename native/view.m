#import <Cocoa/Cocoa.h>
#import <MetalKit/MetalKit.h>
#import <simd/simd.h>

typedef struct {
    simd_float4 fog, direction, sun, ambient, cloudHeight, cloudSpeed, wind, water, extent, tile, oceanFog;
} Environment;

typedef struct {
    simd_float4 originSpacing, eyeAspect, right, up, forward;
    Environment environment;
    simd_float4 options;
} Frame;

enum { NoPack, AmmoPack, EnergyPack, RepairPack, ShieldPack, CloakingPack, JammerPack, MotionPack, PulsePack, InventoryPack, PackKinds };
#import "player.h"
#import "loadout.h"
typedef int (*PlayerUpdate)(void *, PlayerFrame *, double, float, float, float, unsigned);
enum { Jump = 1, Jet = 2, Place = 4, Respawn = 8 };

typedef struct {
    const float *vertices;
    size_t count;
    const float *poses;
    size_t nodes, frames;
    const unsigned char *pixels;
    float duration, stride;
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
    float padding;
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
    const LoadoutInfo *loadouts;
    size_t loadoutCount;
    const float *vertices;
    size_t count, structures;
    const unsigned char *pixels;
    size_t layers;
    const unsigned char *lightmaps;
    size_t lightmapCount;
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
    float powerDuration;
    uint32_t alarmModes;
    const unsigned char *holes;
    const float *environment;
    const unsigned char *sky;
    size_t skyLayers;
    ArmourBuffers armour[3];
    const float *weapon;
    size_t weaponStarts[6];
    float repairParams[8];
    const unsigned char *weaponPixels;
    size_t weaponLayers;
    uint32_t repairPack[2], sensorModel[3][2];
    const float *loader;
    size_t loaderCount;
    ShellBuffers shells[2];
    float grenadeLife;
    const float *debrisVertices;
    size_t debrisVertexCount;
    const unsigned char *debrisPixels;
    size_t debrisLayers, debrisPieces;
    const float *casingVertices;
    size_t casingVertexCount;
    const unsigned char *casingPixels;
    Tracer tracer;
    const unsigned char *tracerPixels;
    Wave wavesByMedium[2];
    float startEye[3], startYaw;
    const Asset *assets;
    size_t assetCount, ambientCount, emitterCount;
    float waterEffect;
    unsigned indoorAudio, rainCount;
    float rainParams[4][4];
    const unsigned char *rainPixels;
    const float *roofs;
    void *simulation;
    PlayerUpdate update;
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
    simd_float4 dropPivot[PackKinds];
    id<MTLBuffer> armourVertices[3], armourPoses[3];
    id<MTLTexture> armourTextures[3];
    NSUInteger armourCounts[3], bodyCounts[3];
    uint32_t repairPack[2], sensorModel[3][2];
    simd_float4 armourClips[3], runClips[3];
    BOOL showHitboxes;
    id<MTLBuffer> buildings, holes, powerKeys, powerLights, marks;
    id<MTLRenderPipelineState> powerPipeline, markPipeline, stationPipeline;
    NSUInteger powerLightCount, markCount;
    NSData *stationLights;
    float powerDuration, powerStart[8];
    id<MTLTexture> buildingTiles, lightmaps, skyTiles, rainTexture;
    id<MTLBuffer> roofs;
    id<MTLRenderPipelineState> rainPipeline, rainHitPipeline;
    simd_float4 rainParams[4];
    unsigned rainCount;
    id<MTLRenderPipelineState> skyPipeline, waterPipeline;
    MTLRenderPassDescriptor *mirrorPass;
    BOOL overview;
    double startTime;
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
    double previous;
    MapLabel *fpsLabel, *playerLabel;
    PlayerOverlay *overlay;
    LoadoutPanel *menu;
    PlayerFrame player;
    BOOL firing, queuedFire;
    CGPoint cursorBeforeCapture;
    NSTimeInterval captureStarted;
    BOOL waitingForRelativeMotion;
    id<MTLBuffer> launcher, loader, grenadeMesh[2], grenadeSpin[2];
    id<MTLTexture> grenadeTiles[2];
    id<MTLRenderPipelineState> grenadePipeline, smokePipeline, wavePipeline, crescentPipeline, bubblePipeline, dropletPipeline, splashPipeline, grenadeBurstPipeline, decalPipeline;
    Wave wavesByMedium[2];
    unsigned grenadeCount[2], spinKeys[2];
    float spinDuration[2], grenadeLife;
    size_t weaponStarts[6];
    float repairParams[8];
    Tracer tracer;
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
    BOOL playing, thirdPerson, mouseJet, queuedJump, captured;
    double lastHUD, equippedAt;
    CFTimeInterval fpsStart;
    NSUInteger sampledFrames, timingGeneration;
    double gpuSeconds;
    NSTimer *benchmarkTimer;
    NSMutableSet<NSString *> *keys;
    BOOL fast;
}
- (BOOL)prepare:(const float *)heights weights:(const unsigned char *)blend
          tiles:(const unsigned char *)pixels origin:(const float *)origin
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
          tiles:(const unsigned char *)pixels origin:(const float *)origin
        spacing:(float)spacing mesh:(const Buildings *)mesh source:(NSString *)source {
    frame.originSpacing = (simd_float4){origin[0],origin[1],origin[2],spacing};
    memcpy(&frame.environment, mesh->environment, sizeof(Environment));
    overlay = [[PlayerOverlay alloc] initWithFrame:self.bounds];
    overlay.wantsLayer = YES;
    overlay.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    overlay.hidden = YES;
    [overlay loadAssets:mesh->assets count:mesh->assetCount ambience:mesh->ambientCount sources:mesh->emitterCount generators:mesh->generatorCount effect:mesh->waterEffect indoors:mesh->indoorAudio];
    [self addSubview:overlay];
    menu=[[LoadoutPanel alloc] initWithFrame:self.bounds];
    menu.items=mesh->loadouts;
    menu.count=mesh->loadoutCount;
    menu.autoresizingMask=NSViewWidthSizable|NSViewHeightSizable;
    menu.hidden=YES;
    [self addSubview:menu];
    simulation = mesh->simulation;
    updatePlayer = mesh->update;
    startTime = CACurrentMediaTime();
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
    weights = [self.device newBufferWithBytes:blend length:65536*4
                                     options:MTLResourceStorageModeShared];
    vertexCount = mesh->count;
    structureCount = mesh->structures;
    if (mesh->generatorCount > 8) return NO;
    stationLights = [NSData dataWithBytes:mesh->stationLights length:mesh->stationLightCount];
    generatorCount = mesh->generatorCount;
    if (generatorCount) {
        powerDuration = mesh->powerDuration;
        powerLightCount = mesh->powerLightCount;
        if (!powerLightCount || !mesh->powerKeyCount || !(powerDuration>0)) return NO;
        powerKeys = [self.device newBufferWithBytes:mesh->powerKeys length:mesh->powerKeyCount*8*sizeof(float) options:MTLResourceStorageModeShared];
        powerLights = [self.device newBufferWithBytes:mesh->powerLights length:powerLightCount*12*sizeof(float) options:MTLResourceStorageModeShared];
        markCount = mesh->markCount;
        if (!markCount) return NO;
        marks = [self.device newBufferWithBytes:mesh->marks length:markCount*12*sizeof(float) options:MTLResourceStorageModeShared];
        if (!powerKeys || !powerLights || !marks) return NO;
    }
    if (generatorCount) memcpy(generators, mesh->generators, generatorCount*sizeof(simd_float4));
    power = (simd_uint2){0,mesh->alarmModes};
    buildings = [self.device newBufferWithBytes:mesh->vertices length:vertexCount*12*sizeof(float)
                                        options:MTLResourceStorageModeShared];
    holes = [self.device newBufferWithBytes:mesh->holes length:65536 options:MTLResourceStorageModeShared];
    memcpy(repairParams,mesh->repairParams,sizeof(repairParams));
    memcpy(weaponStarts, mesh->weaponStarts, sizeof(weaponStarts));
    launcher = [self.device newBufferWithBytes:mesh->weapon length:weaponStarts[5]*12*sizeof(float) options:MTLResourceStorageModeShared];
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
    tracer=mesh->tracer;
    tracerTiles=[self textureArray:mesh->tracerPixels layers:2 edge:256];
    if (!tracerTiles) return NO;
    memcpy(sensorModel,mesh->sensorModel,sizeof(sensorModel));
    memcpy(repairPack,mesh->repairPack,sizeof(repairPack));
    weaponTiles = [self textureArray:mesh->weaponPixels layers:mesh->weaponLayers edge:256];
    if (!launcher || !loader || !weaponTiles) return NO;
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
    tiles = [self textureArray:pixels layers:5 edge:256];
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
        armourCounts[i] = a.targetCount;
        bodyCounts[i] = a.bodyCount;
        armourClips[i] = (simd_float4){(float)a.nodes,(float)a.rootFrames,a.duration,-1};
        runClips[i] = (simd_float4){(float)a.nodes,(float)(a.frames-a.rootFrames),a.stride,0};
        [blit generateMipmapsForTexture:armourTextures[i]];
    }
    // Reuse the first rig's pack vertices, anchored at the base of the mesh.
    for (NSInteger i=0; i<menu.count; i++) {
        unsigned kind=menu.items[i].packKind;
        if (kind) packModel[kind]=menu.items[i].pack;
    }
    packModel[RepairPack]=repairPack;
    for (unsigned kind=1;kind<PackKinds;kind++) {
        if (!packModel[kind]) continue;
        NSUInteger dropStart=armourCounts[0]+weaponStarts[5]+packModel[kind][0];
        NSUInteger dropCount=packModel[kind][1];
        if (!dropCount || dropStart+dropCount>mesh->armour[0].count) return NO;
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
    for (int k=0;k<2;k++) [blit generateMipmapsForTexture:grenadeTiles[k]];
    [blit generateMipmapsForTexture:skyTiles];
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
    p.colorAttachments[0].destinationRGBBlendFactor=tracer.alpha ? MTLBlendFactorOneMinusSourceAlpha : MTLBlendFactorOne;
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
    if (playing) [self captureMouse:YES];
}
- (void)windowWillClose:(NSNotification *)note {
    [overlay silence];
    firing = queuedFire = NO;
    [self captureMouse:NO];
    playing = NO;
    [benchmarkTimer invalidate];
    [NSApp stop:nil];
}

- (void)toggleBenchmark {
    BOOL uncapped = !benchmarkTimer;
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
    [overlay silence];
    firing = queuedFire = NO;
    [self captureMouse:NO];
    mouseJet = queuedJump = NO;
    [keys removeAllObjects];
    fast = NO;
}
- (void)advancePlayer:(double)seconds action:(unsigned)buttons {
    PlayerFrame state = { .eye = {eye.x, eye.y, eye.z} };
    float forward = [keys containsObject:@"w"] - [keys containsObject:@"s"];
    float right = [keys containsObject:@"d"] - [keys containsObject:@"a"];
    state.pitch = pitch;
    buttons |= (power.x & 255u) << 16; // Manual generator outage preview.
    if (thirdPerson) buttons |= 16384;
    if (firing || queuedFire) buttons |= 16;
    queuedFire = NO;
    if (queuedJump || [keys containsObject:@" "]) buttons |= Jump;
    if (menu.hidden && (fast || mouseJet)) buttons |= Jet;
    queuedJump = NO;
    if (!updatePlayer(simulation, &state, seconds, yaw, forward, right, buttons)) {
        if (buttons & (3u<<7)) {
            playerLabel.stringValue = player.placed>=12 ? @"  Target limit reached    X clear  " :
                @"  Aim at clear, level ground 3–180 m away  ";
            lastHUD = CACurrentMediaTime()+1.2;
            return;
        }
        NSBeep();
        return;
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
    player = state;
    [overlay update:state skiing:(buttons & Jump)!=0];
    eye = (simd_float3){state.eye[0], state.eye[1], state.eye[2]};
    if (buttons & (Place | Respawn)) {
        playing = YES;
        pitch = -0.12;
        overlay.hidden = NO;
        playerLabel.hidden = NO;
        [self captureMouse:YES];
        lastHUD = 0;
        equippedAt = CACurrentMediaTime();
    }
    double now = CACurrentMediaTime();
    if (state.deployError) {
        playerLabel.stringValue=[NSString stringWithFormat:@"  %s  ",state.deployError];
        lastHUD=now+1;
        return;
    }
    if (now-lastHUD >= 0.08 || (buttons & (31u<<7))) {
        NSString *mode = state.jetting ? @"JET" : !state.grounded ? @"AIR" :
                         (buttons & Jump) ? @"SKI" : @"GROUND";
        NSString *detail = @"Tab view    Return loadouts    1–4 weapons    5 repair    Ctrl-R throw    T/Y/U targets";
        if (state.activeLoadout || state.wornPack!=RepairPack) {
            const LoadoutInfo *kit=&menu.items[state.activeLoadout];
            NSString *pack=state.wornPack==EnergyPack ? @"    Energy Pack    Ctrl-R throw" :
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
        if (state.placed || state.targetMode || state.returnFire || state.motionSensors) {
            NSString *hit = @"";
            if (state.lastClass) {
                NSString *kind = @[@"Light",@"Medium",@"Heavy"][state.lastClass-1];
                NSString *health = state.lastHealth>0 ? [NSString stringWithFormat:@"%.0f%% left",100*state.lastHealth] : @"destroyed";
                hit = [NSString stringWithFormat:@"%@  −%.3f  %@    ", kind, state.lastDamage, health];
            }
            NSString *motion = @[@"Still",@"Walk",@"Run"][state.targetMode];
            detail = [NSString stringWithFormat:@"%@%u/%u    M %@    J fire %@    Ctrl-J %@    H boxes    X clear",hit,state.targetCount,state.placed,motion,state.returnFire ? @"ON" : @"off",state.motionSensors ? (state.deployedNetwork ? @"Network" : @"Motion sensor") : @"Sight"];
        }
        if (state.generator[0]>0) {
            unsigned bit=1u<<((unsigned)state.generator[0]-1);
            detail = (state.destroyedGenerators & bit) ?
                [NSString stringWithFormat:@"Generator %.0f destroyed    R restore",state.generator[0]] :
                state.generator[2]>0 ?
                [NSString stringWithFormat:@"Generator %.0f    Shield %.0f%%    Integrity %.0f%%",state.generator[0],100*state.generator[1],100*state.generator[2]] :
                [NSString stringWithFormat:@"Generator %.0f disabled    R restore",state.generator[0]];
        }
        if (state.sensorStatus[0]>0) {
            NSString *sensor=state.sensorStatus[0]==1 ? @"Motion sensor" : @"Pulse sensor";
            NSString *condition=state.sensorStatus[1]<=0 ? @"destroyed" : state.sensorStatus[2]>0 ? @"online" : @"disabled";
            detail=[NSString stringWithFormat:@"%@ %@    Integrity %.0f%%",sensor,condition,100*state.sensorStatus[1]];
        }
        if (state.weapon==4 && (state.repairTarget || !state.sensorStatus[0])) {
            detail = state.repairTarget>=9 ?
                [NSString stringWithFormat:@"Repairing %@ sensor    %.0f%%    %.1f m",
                    state.repairTarget==9 ? @"motion" : @"pulse",100*state.repairFraction,state.repairDistance] :
                state.repairTarget>0 ?
                [NSString stringWithFormat:@"Repairing generator %d    %.0f%%    %.1f m",
                    state.repairTarget,100*state.repairFraction,state.repairDistance] :
                state.repairTarget<0 ? @"Repairing armour" :
                [NSString stringWithFormat:@"Repair gun    Hold fire within %.0f m    5 stow    Ctrl-R throw",repairParams[3]];
        }
        if (state.charges)
            detail=[detail stringByAppendingFormat:@"    5 deploy (%u)",state.charges];
        if (state.sensorCount[0]+state.sensorCount[1])
            detail=[detail stringByAppendingFormat:@"    %u deployed    %@",state.sensorCount[0]+state.sensorCount[1],
                state.motionSensors ? @"Enemy sensors" :
                [NSString stringWithFormat:@"%u contacts",state.contacts]];
        switch (state.stationStatus) {
            case 1: detail = @"Inventory station    No power"; break;
            case 2: detail = @"Inventory station    Activating"; break;
            case 3: detail = @"Resupplied    Repairing armour"; break;
            case 4: detail = @"Inventory station    Step off to reuse"; break;
        }
        if ((state.activeLoadout!=state.queuedLoadout || state.activeRepair!=state.queuedRepair) && !state.stationStatus)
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
- (void)keyDown:(NSEvent *)event {
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (playing && menu.hidden && event.keyCode==48) {
        if (!event.isARepeat) thirdPerson=!thirdPerson;
        return;
    }
    if (playing && menu.hidden && (event.keyCode==36 || event.keyCode==76) && menu.count) {
        if (event.isARepeat) return;
        menu.cursor=menu.queued;
        menu.repair=player.queuedRepair;
        menu.hidden=NO;
        menu.needsDisplay=YES;
        [keys removeAllObjects];
        firing=queuedFire=mouseJet=queuedJump=NO;
        return;
    }
    if (!menu.hidden) {
        if (event.isARepeat && (event.keyCode==36 || event.keyCode==76)) return;
        NSInteger before=menu.cursor;
        switch (event.keyCode) {
            case 23: case 87:
                if (!event.isARepeat && menu.cursor && menu.items[menu.cursor].allowsRepair) menu.repair=!menu.repair;
                break;
            case 53: menu.hidden=YES; break;
            case 36: case 76:
                menu.hidden=YES;
                [self advancePlayer:0 action:(((unsigned)menu.cursor+1)<<24) | (menu.repair ? 8192u : 0)];
                break;
            case 126: menu.cursor=(menu.cursor+menu.count-1)%menu.count; break;
            case 125: menu.cursor=(menu.cursor+1)%menu.count; break;
            default: return;
        }
        if (before!=menu.cursor) menu.repair=!menu.cursor || (menu.cursor==menu.queued && player.queuedRepair);
        menu.needsDisplay=YES;
        return;
    }
    if (event.keyCode == 53) [self.window performClose:nil];
    else if ([key isEqualToString:@"p"]) {
        if (event.isARepeat) return;
        mouseJet = queuedJump = NO;
        if (playing) {
            playing = thirdPerson = NO;
            [overlay silence];
            firing = queuedFire = NO;
            [self captureMouse:NO];
            overlay.hidden = YES;
            playerLabel.hidden = YES;
        } else {
            [self advancePlayer:0 action:Place];
        }
    }
    else if (playing && [key isEqualToString:@"5"]) {
        if (!event.isARepeat) [self advancePlayer:0 action:8192];
    }
    else if (playing && [@[@"1",@"2",@"3",@"4"] containsObject:key]) {
        if (!event.isARepeat) [self advancePlayer:0 action:(key.intValue==4 ? 4096 : (unsigned)key.intValue<<5)];
    }
    else if (playing && [@[@"t",@"y",@"u",@"x"] containsObject:key]) {
        if (!event.isARepeat) {
            unsigned command = (unsigned)[@[@"t",@"y",@"u",@"x"] indexOfObject:key]+1;
            [self advancePlayer:0 action:command<<7];
        }
    }
    else if (playing && event.keyCode==38) { // J, Ctrl-J
        if (!event.isARepeat) [self advancePlayer:0 action:(event.modifierFlags & NSEventModifierFlagControl) ? 3072 : 2048];
    }
    else if (playing && [key isEqualToString:@"m"]) {
        if (!event.isARepeat) [self advancePlayer:0 action:1024];
    }
    else if (playing && [key isEqualToString:@"h"]) {
        if (!event.isARepeat) showHitboxes = !showHitboxes;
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
    else if ([key isEqualToString:@"l"]) {
        if (!event.isARepeat) showLabels = !showLabels;
    }
    else if ([key isEqualToString:@"o"]) {
        if (!event.isARepeat) [self togglePower];
    }
    else if ([key isEqualToString:@"i"]) {
        if (!event.isARepeat) hideLightmaps = !hideLightmaps;
    }
    else if ([key isEqualToString:@"b"]) {
        if (!event.isARepeat) hideBuildings = !hideBuildings;
    }
    else if ([key isEqualToString:@"v"]) {
        if (!event.isARepeat) hidePlants = !hidePlants;
    }
    else if ([key isEqualToString:@"g"]) {
        if (!event.isARepeat) overview = !overview;
    }
    else if ([key isEqualToString:@"f"]) {
        if (!event.isARepeat) [self toggleBenchmark];
    }
    else if (key) [keys addObject:key];
}
- (void)keyUp:(NSEvent *)event {
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (key) [keys removeObject:key];
}
- (void)flagsChanged:(NSEvent *)event {
    fast = (event.modifierFlags & NSEventModifierFlagShift) != 0;
}
- (void)mouseMoved:(NSEvent *)event {
    if (playing && captured) [self mouseDragged:event];
}
- (void)mouseDown:(NSEvent *)event {
    if (playing && menu.hidden) firing = queuedFire = YES;
}
- (void)mouseUp:(NSEvent *)event { firing = NO; }
- (void)rightMouseDown:(NSEvent *)event { mouseJet = playing && menu.hidden; }
- (void)rightMouseUp:(NSEvent *)event { mouseJet = NO; }
- (void)rightMouseDragged:(NSEvent *)event {
    if (playing) [self mouseDragged:event];
}
- (void)mouseDragged:(NSEvent *)event {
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
    [NSLayoutConstraint activateConstraints:@[
        [playerLabel.bottomAnchor constraintEqualToAnchor:self.bottomAnchor constant:-18],
        [playerLabel.centerXAnchor constraintEqualToAnchor:self.centerXAnchor],
        [fpsLabel.topAnchor constraintEqualToAnchor:self.topAnchor constant:12],
        [fpsLabel.leadingAnchor constraintEqualToAnchor:self.leadingAnchor constant:12],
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
            float elapsed=camera.options.x-powerStart[i];
            origins[i]=simd_make_float4(generators[i].xyz,elapsed/powerDuration);
        }
        [enc setVertexBuffer:powerKeys ?: buildings offset:0 atIndex:4];
        [enc setVertexBytes:origins length:sizeof(origins) atIndex:5];
        unsigned blink = 0;
        if (stationLights.length) {
            NSUInteger index=(NSUInteger)(camera.options.x*30.0f)%stationLights.length;
            blink=((const uint8_t *)stationLights.bytes)[index];
        }
        [enc setVertexBytes:&blink length:sizeof(blink) atIndex:6];
        float idle[5][4]={0};
        [enc setVertexBytes:playing ? player.stationPose : idle length:sizeof(idle) atIndex:7];
        unsigned baked = !hideLightmaps;
        [enc setFragmentBytes:&baked length:sizeof(baked) atIndex:2];
        NSUInteger start = hideBuildings ? structureCount : 0;
        NSUInteger end = hidePlants ? structureCount : vertexCount;
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:start vertexCount:end-start];
        if (!hideBuildings && powerLightCount) {
            [enc setDepthStencilState:effectDepth];
            if (supply.w || supply.z) {
                [enc setRenderPipelineState:markPipeline];
                [enc setVertexBuffer:marks offset:0 atIndex:0];
                [enc setDepthBias:-1 slopeScale:-1 clamp:0];
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:markCount];
                [enc setDepthBias:0 slopeScale:0 clamp:0];
            }
            [enc setRenderPipelineState:powerPipeline];
            [enc setVertexBuffer:powerLights offset:0 atIndex:0];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:powerLightCount];
            [enc setDepthStencilState:depth];
        }
        if (!hideBuildings && playing && player.stationCount) {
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
    if (playing && (player.droppedCount || player.sensorCount[0] || player.sensorCount[1] || player.sensorCount[2])) {
        [enc setRenderPipelineState:dropPipeline];
        [enc setVertexBuffer:loader offset:0 atIndex:4];
        [enc setVertexBuffer:armourVertices[0] offset:0 atIndex:0];
        [enc setFragmentTexture:armourTextures[0] atIndex:0];
        [enc setFragmentTexture:weaponTiles atIndex:1];
        for (unsigned k=0; k<3; ++k) {
            unsigned count=player.sensorCount[k];
            if (!count) continue;
            simd_float4 pivot={0,0,0,k==2 ? 2.f : 1.f};
            [enc setVertexBytes:player.sensors[k] length:count*sizeof(player.sensors[k][0]) atIndex:2];
            [enc setVertexBytes:&pivot length:sizeof(pivot) atIndex:3];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:armourCounts[0]+weaponStarts[5]+sensorModel[k][0]
                vertexCount:sensorModel[k][1] instanceCount:count];
        }
        for (unsigned i=0; i<player.droppedCount; ++i) {
            unsigned kind=player.dropKind[i];
            if (!packModel[kind]) continue;
            const uint32_t *pack=packModel[kind];
            [enc setVertexBytes:player.drops[i] length:sizeof(player.drops[i]) atIndex:2];
            [enc setVertexBytes:&dropPivot[kind] length:sizeof(dropPivot[kind]) atIndex:3];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle
                vertexStart:armourCounts[0]+weaponStarts[5]+pack[0] vertexCount:pack[1]];
        }
    }
    unsigned targets = showHitboxes ? 0 : player.targetCount;
    if (playing && (targets || player.chase.pose.count)) {
        [enc setRenderPipelineState:armourPipeline];
        [enc setFragmentTexture:weaponTiles atIndex:1];
        for (unsigned i=0; i<targets+(player.chase.pose.count!=0); ++i) {
            BOOL local=i==targets;
            const float *body=local ? player.chase.body : player.targets[i];
            unsigned k = (unsigned)body[7];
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
            if (local) {
                if (player.cloaked) [enc setRenderPipelineState:cloakedArmour];
                // Skip the six marker vertices and the practice target's weapon.
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6 vertexCount:bodyCounts[k]];
                unsigned slot=player.weapon;
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:6+armourCounts[k]+weaponStarts[slot]
                       vertexCount:weaponStarts[slot+1]-weaponStarts[slot]];
                const LoadoutInfo *kit=&menu.items[player.activeLoadout];
                const uint32_t *pack=packModel[player.wornPack];
                if (!pack && !player.activeRepair && !kit->packKind) pack=kit->pack;
                if (pack && pack[1]) [enc drawPrimitives:MTLPrimitiveTypeTriangle
                    vertexStart:6+armourCounts[k]+weaponStarts[5]+pack[0] vertexCount:pack[1]];
            } else {
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:armourCounts[k]+6];
            }
        }
    }
    if (playing && showHitboxes && player.targetCount) {
        [enc setRenderPipelineState:practicePipeline];
        [enc setVertexBytes:player.targets length:sizeof(player.targets) atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:36 instanceCount:player.targetCount];
    }
}

// Reject the river only when its entire rectangle lies outside a view plane.
- (BOOL)waterInView {
    unsigned outside = 31;
    for (int i = 0; i < 4; ++i) {
        simd_float3 p = frame.environment.water.xyz;
        if (i & 1) p.x += frame.environment.extent.x;
        if (i & 2) p.y += frame.environment.extent.y;
        simd_float3 d = p - frame.eyeAspect.xyz;
        float z = simd_dot(d,frame.forward.xyz);
        float x = simd_dot(d,frame.right.xyz)*frame.forward.w/frame.eyeAspect.w;
        float y = simd_dot(d,frame.up.xyz)*frame.forward.w;
        outside &= (z < 0.15f) | ((x < -z)<<1) | ((x > z)<<2) | ((y < -z)<<3) | ((y > z)<<4);
    }
    return outside == 0;
}

// Render the mirrored camera at half resolution. Allocate only on size changes.
- (BOOL)drawReflection:(id<MTLCommandBuffer>)cmd {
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
    mirrored.eyeAspect.z = 2*frame.environment.water.z - frame.eyeAspect.z;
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
    float segments[32][8];
    unsigned segmentCount=0;
    unsigned waveCount=0;
    unsigned count=0, shells[2]={0};
    for (int i=0;i<40;i++) {
        const float *shot=player.effects[i];
        if (i<32 && player.tracers[i][3]>0)
            memcpy(segments[segmentCount++],player.tracers[i],sizeof(segments[0]));
        if (i<32 && shot[7]==1) continue;
        // Both grenade explosions consist entirely of particle emitters.
        if (i>=32 && shot[7]==2) continue;
        BOOL wetImpact=i>=32 && shot[7]==3 && shot[3]<0 && shot[5]>0;
        simd_float4 water=frame.environment.water;
        // Mortar impacts use the script depth tolerance. Other effects use the surface.
        BOOL submerged=(i<32 || shot[7]!=3) && waterPipeline && shot[2]<water.z &&
            shot[0]>=water.x && shot[0]<=water.x+frame.environment.extent.x &&
            shot[1]>=water.y && shot[1]<=water.y+frame.environment.extent.y;
        if ((wetImpact || submerged)!=underwater) continue;
        if (i<32 && shot[3]>0 && (shot[7]==2 || shot[7]==3)) {
            unsigned k=(unsigned)shot[7]-2;
            live[k][shells[k]++]=(simd_float4){shot[0],shot[1],shot[2],(grenadeLife-shot[3])/spinDuration[k]};
        } else if (shot[3]!=0) {
            if (i>=32 && shot[7]==3 && shot[3]<0) {
                float age=shot[4]+shot[3];
                if (age>=0 && age<wave.life)
                    waves[waveCount++]=(simd_float4){shot[0],shot[1],shot[2],age};
            }
            memcpy(effects[count++],shot,sizeof(effects[0]));
        }
    }
    [enc setDepthStencilState:depth];
    for (int k=0;k<2;k++) {
        if (!shells[k]) continue;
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
    for (int i=0; i<2; i++) {
        unsigned particles=(unsigned)player.chase.jets[i][0][3];
        if (!particles) continue;
        unsigned wet=underwater;
        [enc setRenderPipelineState:jetPipeline];
        [enc setVertexBytes:player.chase.jets[i] length:sizeof(player.chase.jets[i]) atIndex:2];
        [enc setFragmentTexture:weaponTiles atIndex:0];
        [enc setFragmentBytes:&wet length:sizeof(wet) atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:particles+1];
    }
    if (segmentCount) {
        tracer.viewportHeight=(float)self.drawableSize.height;
        unsigned wet=underwater ? 1 : 0;
        [enc setRenderPipelineState:tracerPipeline];
        [enc setVertexBytes:segments length:segmentCount*sizeof(segments[0]) atIndex:2];
        [enc setVertexBytes:&tracer length:sizeof(tracer) atIndex:3];
        [enc setFragmentBytes:&wet length:sizeof(wet) atIndex:2];
        [enc setFragmentTexture:tracerTiles atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:12 instanceCount:segmentCount];
    }
    if (waveCount) {
        [enc setRenderPipelineState:wavePipeline];
        [enc setVertexBuffer:samples offset:0 atIndex:0];
        [enc setVertexBytes:waves length:waveCount*sizeof(simd_float4) atIndex:2];
        [enc setVertexBytes:&wave length:sizeof(wave) atIndex:3];
        [enc setVertexBuffer:holes offset:0 atIndex:4];
        [enc setFragmentBuffer:holes offset:0 atIndex:0];
        [enc setFragmentTexture:grenadeTiles[1] atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6*wave.segments*wave.rows instanceCount:waveCount];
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
    for (unsigned k=0;k<sizeof(player.smoke)/sizeof(player.smoke[0]);k++) {
        if (!player.smokeCount[k]) continue;
        const struct Batch *batch=&batches[k<20 ? k : 20+(k-20)%4];
        if (batch->submerged!=underwater) continue;
        [enc setFragmentTexture:grenadeTiles[batch->shell] atIndex:0];
        [enc setRenderPipelineState:batch->pipeline];
        [enc setFragmentBytes:&batch->layer length:sizeof(batch->layer) atIndex:2];
        // Player spray originates at our feet and needs a closer fade than weapon smoke.
        float fadeScale=k>=36 ? 0.25f : 1.f;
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
    if (underwater || player.health<=0) return;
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
- (void)drawRect:(NSRect)rect {
    if (!pipeline || !self.drawableSize.height) return;
    double now = CACurrentMediaTime();
    float dt = previous ? fmin(now-previous,0.1) : 0;
    previous = now;
    simd_float3 right = {cosf(yaw),-sinf(yaw),0};
    simd_float3 forward = {sinf(yaw)*cosf(pitch),cosf(yaw)*cosf(pitch),sinf(pitch)};
    if (playing) {
        if (self.window.isKeyWindow) [self advancePlayer:dt action:0];
    } else {
        simd_float3 motion = forward * ([keys containsObject:@"w"]-[keys containsObject:@"s"])
                           + right * ([keys containsObject:@"d"]-[keys containsObject:@"a"]);
        motion.z += [keys containsObject:@"e"]-[keys containsObject:@"q"];
        eye += motion * (dt * (fast ? 300.f : 85.f) / fmaxf(1,simd_length(motion)));
    }
    simd_float3 camera=eye;
    if (playing && player.chase.pose.count) {
        const float *p=player.chase.camera;
        camera=(simd_float3){p[0],p[1],p[2]};
        float angle=pitch-player.chase.tilt;
        forward=(simd_float3){sinf(yaw)*cosf(angle),cosf(yaw)*cosf(angle),sinf(angle)};
    }
    frame.eyeAspect = simd_make_float4(camera,self.drawableSize.width/self.drawableSize.height);
    frame.right = simd_make_float4(right,0);
    frame.up = simd_make_float4(simd_cross(right,forward),0);
    frame.forward = simd_make_float4(forward,playing && player.chase.pose.count ? chaseScale : eyeScale);
    frame.options = (simd_float4){now-startTime, overview ? 1.f : 0.f, 0, player.weapon};
    [self projectLandmarks];
    MTLRenderPassDescriptor *pass = self.currentRenderPassDescriptor;
    if (!pass) return;
    id<MTLCommandBuffer> cmd = [queue commandBuffer];
    BOOL reflectWater = waterPipeline && [self waterInView] && [self drawReflection:cmd];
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
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
    }
    if (rainCount) {
        [enc setDepthStencilState:effectDepth];
        [enc setRenderPipelineState:rainHitPipeline];
        [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:1];
        [enc setVertexBuffer:samples offset:0 atIndex:0];
        [enc setVertexBuffer:holes offset:0 atIndex:4];
        [enc setVertexBytes:&frame length:sizeof(frame) atIndex:1];
        [enc setVertexBytes:rainParams length:sizeof(rainParams) atIndex:2];
        [enc setVertexBuffer:roofs offset:0 atIndex:3];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:rainCount];
        [enc setRenderPipelineState:rainPipeline];
        [enc setFragmentTexture:rainTexture atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:rainCount];
    }
    if (playing) [self drawPlayer:enc underwater:NO];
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

int show_terrain(const Buildings *mesh, const float *heights, const unsigned char *blend, const unsigned char *pixels,
                 const float *xyz, size_t count, const float *origin, float spacing,
                 const char *shader, const char *title) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return 1;
        NSRect rect = NSMakeRect(0,0,1100,720);
        Landscape *view = [[Landscape alloc] initWithFrame:rect device:device];
        if (![view prepare:heights weights:blend tiles:pixels origin:origin spacing:spacing mesh:mesh source:@(shader)]) return 2;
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
        [window makeKeyAndOrderFront:nil];
        [window makeFirstResponder:view];
        [NSApp activate];
        [NSApp run];
    }
    return 0;
}

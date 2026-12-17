#import <Cocoa/Cocoa.h>
#import <MetalKit/MetalKit.h>
#import <simd/simd.h>

typedef struct {
    simd_float4 fog, direction, sun, ambient, cloudHeight, cloudSpeed, wind, water, extent, tile;
} Environment;

typedef struct {
    simd_float4 originSpacing, eyeAspect, right, up, forward;
    Environment environment;
    simd_float4 options;
} Frame;

#import "player.h"
typedef int (*PlayerUpdate)(void *, PlayerFrame *, double, float, float, float, unsigned);
enum { Jump = 1, Jet = 2, Place = 4, Respawn = 8 };

typedef struct {
    const float *vertices;
    size_t count, structures;
    const unsigned char *pixels;
    size_t layers;
    const unsigned char *holes;
    const float *environment;
    const unsigned char *sky;
    size_t skyLayers;
    const float *weapon;
    size_t weaponStarts[4];
    const unsigned char *weaponPixels;
    const Asset *assets;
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
    id<MTLRenderPipelineState> pipeline, buildingPipeline;
    id<MTLBuffer> buildings, holes;
    id<MTLTexture> buildingTiles, skyTiles;
    id<MTLRenderPipelineState> skyPipeline, waterPipeline;
    MTLRenderPassDescriptor *mirrorPass;
    BOOL overview;
    double startTime;
    NSUInteger vertexCount, structureCount;
    BOOL hideBuildings, hidePlants;
    id<MTLDepthStencilState> depth;
    id<MTLBuffer> samples, weights;
    id<MTLTexture> tiles;
    NSData *points;
    NSMutableArray<MapLabel *> *labels;
    BOOL showLabels;
    Frame frame;
    simd_float3 eye;
    float yaw, pitch;
    double previous;
    MapLabel *fpsLabel, *playerLabel;
    PlayerOverlay *overlay;
    PlayerFrame player;
    BOOL firing, queuedFire;
    id<MTLBuffer> launcher;
    size_t weaponStarts[4];
    id<MTLTexture> weaponTiles;
    id<MTLRenderPipelineState> launcherPipeline, effectPipeline;
    id<MTLDepthStencilState> effectDepth;
    void *simulation;
    PlayerUpdate updatePlayer;
    BOOL playing, mouseJet, queuedJump, captured;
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
    MTLTextureDescriptor *desc = [MTLTextureDescriptor
        texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm_sRGB
        width:edge height:edge mipmapped:YES];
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
    // Start within sight of the river or the west base under mission fog.
    eye = frame.environment.water.w > 0 ? (simd_float3){-155,-380,155} : (simd_float3){-343,-55,227};
    yaw = 0;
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
    [overlay loadAssets:mesh->assets];
    [self addSubview:overlay];
    simulation = mesh->simulation;
    updatePlayer = mesh->update;
    startTime = CACurrentMediaTime();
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
    buildings = [self.device newBufferWithBytes:mesh->vertices length:vertexCount*12*sizeof(float)
                                        options:MTLResourceStorageModeShared];
    holes = [self.device newBufferWithBytes:mesh->holes length:65536 options:MTLResourceStorageModeShared];
    memcpy(weaponStarts, mesh->weaponStarts, sizeof(weaponStarts));
    launcher = [self.device newBufferWithBytes:mesh->weapon length:weaponStarts[3]*12*sizeof(float) options:MTLResourceStorageModeShared];
    weaponTiles = [self textureArray:mesh->weaponPixels layers:39 edge:256];
    if (!launcher || !weaponTiles) return NO;
    tiles = [self textureArray:pixels layers:5 edge:256];
    buildingTiles = [self textureArray:mesh->pixels layers:mesh->layers edge:256];
    skyTiles = [self textureArray:mesh->sky layers:mesh->skyLayers edge:512];
    if (!skyTiles || !tiles || !buildingTiles || !buildings || !holes || !queue) return NO;
    id<MTLCommandBuffer> upload = [queue commandBuffer];
    id<MTLBlitCommandEncoder> blit = [upload blitCommandEncoder];
    [blit generateMipmapsForTexture:weaponTiles];
    [blit generateMipmapsForTexture:skyTiles];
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
    p.vertexFunction = [lib newFunctionWithName:@"effectVertex"];
    p.fragmentFunction = [lib newFunctionWithName:@"effectFragment"];
    effectPipeline = [self.device newRenderPipelineStateWithDescriptor:p error:&error];
    if (!effectPipeline) { NSLog(@"Effect pipeline failed %@",error); return NO; }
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
        simd_float3 d = (simd_float3){xyz[i*4],xyz[i*4+1],xyz[i*4+2]} - eye;
        float z = simd_dot(d,frame.forward.xyz);
        if (!showLabels || z < 0.15 || z > 4000) { label.hidden = YES; continue; }
        float x = simd_dot(d,frame.right.xyz)*1.45f/(z*frame.eyeAspect.w);
        float y = simd_dot(d,frame.up.xyz)*1.45f/z;
        label.hidden = fabsf(x)>1 || fabsf(y)>1;
        if (label.hidden) continue;
        if (self.isFlipped) y = -y;
        [label setFrameOrigin:NSMakePoint(round((size.width*(1+x)-label.frame.size.width)/2),
                                          round((size.height*(1+y)-label.frame.size.height)/2))];
    }
}
- (BOOL)acceptsFirstResponder { return YES; }
- (void)captureMouse:(BOOL)enabled {
    if (enabled == captured) return;
    if (CGAssociateMouseAndMouseCursorPosition(!enabled) != kCGErrorSuccess) return;
    captured = enabled;
    if (enabled) [NSCursor hide]; else [NSCursor unhide];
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
    if (firing || queuedFire) buttons |= 16;
    queuedFire = NO;
    if (queuedJump || [keys containsObject:@" "]) buttons |= Jump;
    if (fast || mouseJet) buttons |= Jet;
    queuedJump = NO;
    if (!updatePlayer(simulation, &state, seconds, yaw, forward, right, buttons)) {
        NSBeep();
        return;
    }
    if (player.weapon != state.weapon) equippedAt = CACurrentMediaTime();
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
    if (now-lastHUD >= 0.08) {
        NSString *mode = state.jetting ? @"JET" : !state.grounded ? @"AIR" :
                         (buttons & Jump) ? @"SKI" : @"GROUND";
        playerLabel.stringValue = [NSString stringWithFormat:
            @"  %@    %.1f m/s    Energy %.0f%%    ·    1–3 weapons    LMB fire    Space ski    RMB jet    P fly  ",
            mode, state.speed, state.energy * (100.0 / 60.0)];
        lastHUD = now;
    }
}
- (void)keyDown:(NSEvent *)event {
    NSString *key = event.charactersIgnoringModifiers.lowercaseString;
    if (event.keyCode == 53) [self.window performClose:nil];
    else if ([key isEqualToString:@"p"]) {
        if (event.isARepeat) return;
        mouseJet = queuedJump = NO;
        if (playing) {
            playing = NO;
            [overlay silence];
            firing = queuedFire = NO;
            [self captureMouse:NO];
            overlay.hidden = YES;
            playerLabel.hidden = YES;
        } else {
            [self advancePlayer:0 action:Place];
        }
    }
    else if (playing && [@[@"1",@"2",@"3"] containsObject:key]) {
        if (!event.isARepeat) [self advancePlayer:0 action:(unsigned)key.intValue<<5];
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
    if (playing) firing = queuedFire = YES;
}
- (void)mouseUp:(NSEvent *)event { firing = NO; }
- (void)rightMouseDown:(NSEvent *)event { mouseJet = playing; }
- (void)rightMouseUp:(NSEvent *)event { mouseJet = NO; }
- (void)rightMouseDragged:(NSEvent *)event {
    if (playing) [self mouseDragged:event];
}
- (void)mouseDragged:(NSEvent *)event {
    yaw += event.deltaX * 0.005;
    pitch = fminf(1.54,fmaxf(-1.54,pitch-event.deltaY*0.005));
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
        NSUInteger start = hideBuildings ? structureCount : 0;
        NSUInteger end = hidePlants ? structureCount : vertexCount;
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:start vertexCount:end-start];
    }
}

// Reject the river only when its entire rectangle lies outside a view plane.
- (BOOL)waterInView {
    unsigned outside = 31;
    for (int i = 0; i < 4; ++i) {
        simd_float3 p = frame.environment.water.xyz;
        if (i & 1) p.x += frame.environment.extent.x;
        if (i & 2) p.y += frame.environment.extent.y;
        simd_float3 d = p - eye;
        float z = simd_dot(d,frame.forward.xyz);
        float x = simd_dot(d,frame.right.xyz)*1.45f/frame.eyeAspect.w;
        float y = simd_dot(d,frame.up.xyz)*1.45f;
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
    mirrored.eyeAspect.z = 2*frame.environment.water.z - eye.z;
    mirrored.up.z *= -1;
    mirrored.forward.z *= -1;
    mirrored.options.z = 1;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:mirrorPass];
    if (!enc) return NO;
    [self drawScene:enc camera:mirrored];
    [enc endEncoding];
    return YES;
}

- (void)drawPlayer:(id<MTLRenderCommandEncoder>)enc {
    [enc setFragmentTexture:weaponTiles atIndex:0];
    [enc setRenderPipelineState:effectPipeline];
    [enc setDepthStencilState:effectDepth];
    float effects[40][8];
    unsigned count=0;
    for (int i=0;i<40;i++) {
        if (player.effects[i][3]!=0)
            memcpy(effects[count++],player.effects[i],sizeof(effects[0]));
    }
    if (count) {
        [enc setVertexBytes:effects length:count*sizeof(effects[0]) atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:count];
    }
    if (player.health<=0) return;
    unsigned slot=player.weapon;
    simd_float4 gun = {player.cooldown,player.ammo,player.grounded ? player.speed : 0,
                       fmax(0,1-4*(CACurrentMediaTime()-equippedAt))};
    [enc setDepthStencilState:depth];
    [enc setRenderPipelineState:launcherPipeline];
    [enc setVertexBuffer:launcher offset:0 atIndex:0];
    [enc setVertexBytes:&gun length:sizeof(gun) atIndex:2];
    [enc setVertexBytes:&player.angle length:sizeof(float) atIndex:3];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:weaponStarts[slot]
           vertexCount:weaponStarts[slot+1]-weaponStarts[slot]];
    float flashStrength = 1-(player.cycle-player.cooldown)/(slot==1 ? 0.06f : 0.1f);
    if (flashStrength>0) {
        float flash[8] = {gun.x,gun.z,gun.w,flashStrength,0,0,0,3};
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
    frame.eyeAspect = simd_make_float4(eye,self.drawableSize.width/self.drawableSize.height);
    frame.right = simd_make_float4(right,0);
    frame.up = simd_make_float4(simd_cross(right,forward),0);
    frame.forward = simd_make_float4(forward,0);
    frame.options = (simd_float4){now-startTime, overview ? 1.f : 0.f, 0, player.weapon};
    [self projectLandmarks];
    MTLRenderPassDescriptor *pass = self.currentRenderPassDescriptor;
    if (!pass) return;
    id<MTLCommandBuffer> cmd = [queue commandBuffer];
    BOOL reflectWater = waterPipeline && [self waterInView] && [self drawReflection:cmd];
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:pass];
    [self drawScene:enc camera:frame];
    if (reflectWater) {
        [enc setRenderPipelineState:waterPipeline];
        [enc setFragmentTexture:mirrorPass.colorAttachments[0].texture atIndex:2];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
    }
    if (playing) [self drawPlayer:enc];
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
        NSWindow *window = [[NSWindow alloc] initWithContentRect:rect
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

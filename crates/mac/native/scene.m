// Draws whatever src/engine/draw.rs lists and reports input. It knows nothing
// about the game.
#import <Cocoa/Cocoa.h>
#import <MetalKit/MetalKit.h>
#import "scene.h"

enum { Opaque, Alpha, Additive, Subtractive, Blends };
enum { Samples = 4, FramesInFlight = 3 };
static const MTLPixelFormat Color = MTLPixelFormatBGRA8Unorm, Depth = MTLPixelFormatDepth32Float;
// Modes that concern the pipeline rather than the shader.
enum { TwoSided = 128, NoDepth = 256, OnTop = 512, SameDepth = 1024, Screen = 1 };

@interface SceneRenderer : NSObject
@property(readonly) id<MTLDevice> device;
@end
@implementation SceneRenderer {
    id<MTLCommandQueue> queue;
    id<MTLRenderPipelineState> pipelines[Blends];
    // Writes or not, by never, nearer and equal.
    id<MTLDepthStencilState> depths[2][3];
    id<MTLSamplerState> tiled, edge;
    id<MTLTexture> white;
    NSMutableDictionary<NSNumber *, id<MTLTexture>> *textures;
    NSMutableDictionary<NSNumber *, id<MTLBuffer>> *buffers;
    id<MTLBuffer> moving[FramesInFlight];
    NSUInteger turn;
    dispatch_semaphore_t free;
    MTLRenderPassDescriptor *shadePass, *pass;
    // Set when a picture was too much to draw without memory for its samples.
    _Atomic(BOOL) heavy;
    // Milliseconds of pictures that the graphics chip has finished.
    NSMutableArray<NSNumber *> *finished;
    // Seconds that the last picture waited for the graphics chip.
    @public CFTimeInterval waited;
}
- (instancetype)initWithShader:(NSString *)shader {
    self = [super init];
    _device = MTLCreateSystemDefaultDevice();
    queue = [_device newCommandQueue];
    NSError *error = nil;
    id<MTLLibrary> library = queue ? [_device newLibraryWithSource:shader options:nil error:&error] : nil;
    if (!library) { NSLog(@"Scene shader: %@", error); return nil; }
    MTLBlendFactor from[] = {MTLBlendFactorOne, MTLBlendFactorSourceAlpha, MTLBlendFactorSourceAlpha, MTLBlendFactorZero};
    MTLBlendFactor to[] = {MTLBlendFactorZero, MTLBlendFactorOneMinusSourceAlpha, MTLBlendFactorOne, MTLBlendFactorOneMinusSourceColor};
    for (int i = 0; i < Blends; i++) {
        MTLRenderPipelineDescriptor *p = [MTLRenderPipelineDescriptor new];
        p.vertexFunction = [library newFunctionWithName:@"sceneVertex"];
        p.fragmentFunction = [library newFunctionWithName:@"sceneFragment"];
        p.rasterSampleCount = Samples;
        p.depthAttachmentPixelFormat = Depth;
        MTLRenderPipelineColorAttachmentDescriptor *c = p.colorAttachments[0];
        c.pixelFormat = Color;
        c.blendingEnabled = i != Opaque;
        c.sourceRGBBlendFactor = from[i];
        c.destinationRGBBlendFactor = to[i];
        c.sourceAlphaBlendFactor = MTLBlendFactorZero;
        c.destinationAlphaBlendFactor = MTLBlendFactorOne;
        pipelines[i] = [_device newRenderPipelineStateWithDescriptor:p error:&error];
        if (!pipelines[i]) { NSLog(@"Scene pipeline: %@", error); return nil; }
    }
    MTLCompareFunction tests[] = {MTLCompareFunctionAlways, MTLCompareFunctionLessEqual, MTLCompareFunctionEqual};
    for (int writes = 0; writes < 2; writes++) for (int i = 0; i < 3; i++) {
        MTLDepthStencilDescriptor *d = [MTLDepthStencilDescriptor new];
        d.depthCompareFunction = tests[i];
        d.depthWriteEnabled = writes;
        depths[writes][i] = [_device newDepthStencilStateWithDescriptor:d];
    }
    MTLSamplerDescriptor *s = [MTLSamplerDescriptor new];
    s.minFilter = s.magFilter = MTLSamplerMinMagFilterLinear;
    edge = [_device newSamplerStateWithDescriptor:s];
    s.mipFilter = MTLSamplerMipFilterLinear;
    s.maxAnisotropy = 8;
    s.sAddressMode = s.tAddressMode = MTLSamplerAddressModeRepeat;
    tiled = [_device newSamplerStateWithDescriptor:s];
    textures = [NSMutableDictionary new];
    buffers = [NSMutableDictionary new];
    free = dispatch_semaphore_create(FramesInFlight);
    uint8_t one[4] = {255, 255, 255, 255};
    white = [self texture:one width:1 height:1];
    return self;
}
- (id<MTLTexture>)texture:(const uint8_t *)pixels width:(NSUInteger)width height:(NSUInteger)height {
    BOOL mips = width > 1 && height > 1;
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                                                 width:width height:height mipmapped:mips];
    id<MTLTexture> texture = [_device newTextureWithDescriptor:d];
    [texture replaceRegion:MTLRegionMake2D(0, 0, width, height) mipmapLevel:0 withBytes:pixels bytesPerRow:width * 4];
    return texture;
}
// Each picture and buffer comes only once, so this must see every frame, even
// one that isn't drawn.
- (void)load:(const SceneFrame *)f {
    if (f->imageCount) {
        id<MTLCommandBuffer> commands = [queue commandBuffer];
        id<MTLBlitCommandEncoder> blit = [commands blitCommandEncoder];
        for (size_t i = 0; i < f->imageCount; i++) {
            const SceneImage *image = f->images + i;
            if (!image->width) {
                [textures removeObjectForKey:@(image->id)];
                continue;
            }
            id<MTLTexture> texture = [self texture:image->pixels width:image->width height:image->height];
            textures[@(image->id)] = texture;
            if (texture.mipmapLevelCount > 1) [blit generateMipmapsForTexture:texture];
        }
        [blit endEncoding];
        [commands commit];
    }
    for (size_t i = 0; i < f->bufferCount; i++) {
        const SceneBuffer *b = f->buffers + i;
        if (b->count) buffers[@(b->id)] = [_device newBufferWithBytes:b->vertices length:b->count * sizeof(SceneVertex)
                                                              options:MTLResourceStorageModeShared];
        else [buffers removeObjectForKey:@(b->id)];
    }
}
// The caller presents and commits. Nothing waits for the graphics card here
// unless it is three pictures behind.
- (id<MTLCommandBuffer>)draw:(const SceneFrame *)f into:(id<MTLTexture>)result {
    CFTimeInterval start = CACurrentMediaTime();
    dispatch_semaphore_wait(free, DISPATCH_TIME_FOREVER);
    waited = CACurrentMediaTime() - start;
    dispatch_semaphore_t done = free;
    id<MTLCommandBuffer> commands = [queue commandBuffer];
    [commands addCompletedHandler:^(id<MTLCommandBuffer> b) {
        if (b.error) NSLog(@"Scene: %@", b.error);
        if (b.error.code == MTLCommandBufferErrorMemoryless) self->heavy = YES;
        @synchronized (self) { [self->finished addObject:@((b.GPUEndTime - b.GPUStartTime) * 1000)]; }
        dispatch_semaphore_signal(done);
    }];
    turn = (turn + 1) % FramesInFlight;
    NSUInteger length = f->vertexCount * sizeof(SceneVertex);
    if (length) {
        if (moving[turn].length < length)
            moving[turn] = [_device newBufferWithLength:length * 3 / 2 options:MTLResourceStorageModeShared];
        memcpy(moving[turn].contents, f->vertices, length);
    }
    if (f->shadeCount && [self makeShades]) {
        id<MTLRenderCommandEncoder> e = [commands renderCommandEncoderWithDescriptor:shadePass];
        [self encode:e draws:f->shadeDraws count:f->shadeDrawCount views:f->shades count:f->shadeCount
               width:SceneShadeSize height:SceneShadeSize];
        [e endEncoding];
    }
    [self passInto:result].colorAttachments[0].clearColor = MTLClearColorMake(f->views->fog[0], f->views->fog[1], f->views->fog[2], 1);
    id<MTLRenderCommandEncoder> e = [commands renderCommandEncoderWithDescriptor:pass];
    // The window's picture can go on to the screen.
    pass.colorAttachments[0].resolveTexture = nil;
    [self encode:e draws:f->draws count:f->drawCount views:f->views count:f->viewCount
           width:result.width height:result.height];
    [e endEncoding];
    return commands;
}
// The picture that shadows are drawn into.
- (BOOL)makeShades {
    if (shadePass) return YES;
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:Color width:SceneShadeSize
                                                                                height:SceneShadeSize mipmapped:NO];
    d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    d.storageMode = MTLStorageModePrivate;
    id<MTLTexture> result = [_device newTextureWithDescriptor:d];
    d.textureType = MTLTextureType2DMultisample;
    d.sampleCount = Samples;
    d.usage = MTLTextureUsageRenderTarget;
    d.storageMode = MTLStorageModeMemoryless;
    id<MTLTexture> color = [_device newTextureWithDescriptor:d];
    d.pixelFormat = Depth;
    id<MTLTexture> depth = [_device newTextureWithDescriptor:d];
    if (!result || !color || !depth) return NO;
    shadePass = [MTLRenderPassDescriptor renderPassDescriptor];
    shadePass.colorAttachments[0].texture = color;
    shadePass.colorAttachments[0].resolveTexture = result;
    shadePass.colorAttachments[0].loadAction = MTLLoadActionClear;
    shadePass.colorAttachments[0].storeAction = MTLStoreActionMultisampleResolve;
    shadePass.depthAttachment.texture = depth;
    shadePass.depthAttachment.loadAction = MTLLoadActionClear;
    shadePass.depthAttachment.storeAction = MTLStoreActionDontCare;
    shadePass.depthAttachment.clearDepth = 1;
    textures[@(SceneShades)] = result;
    return YES;
}
- (NSArray<NSNumber *> *)takeFinished {
    @synchronized (self) {
        NSArray *result = finished;
        finished = [NSMutableArray new];
        return result;
    }
}
// Draw into a picture of this size. Its samples and depths exist only while the
// graphics card draws, so they take no memory
// unless there is too much to draw.
- (MTLRenderPassDescriptor *)passInto:(id<MTLTexture>)result {
    id<MTLTexture> last = pass.colorAttachments[0].texture;
    MTLStorageMode storage = heavy ? MTLStorageModePrivate : MTLStorageModeMemoryless;
    if (last.width != result.width || last.height != result.height || last.storageMode != storage) {
        MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:Color width:result.width
                                                                                    height:result.height mipmapped:NO];
        d.usage = MTLTextureUsageRenderTarget;
        d.textureType = MTLTextureType2DMultisample;
        d.sampleCount = Samples;
        d.storageMode = storage;
        pass = [MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture = [_device newTextureWithDescriptor:d];
        pass.colorAttachments[0].loadAction = MTLLoadActionClear;
        pass.colorAttachments[0].storeAction = MTLStoreActionMultisampleResolve;
        d.pixelFormat = Depth;
        pass.depthAttachment.texture = [_device newTextureWithDescriptor:d];
        pass.depthAttachment.loadAction = MTLLoadActionClear;
        pass.depthAttachment.storeAction = MTLStoreActionDontCare;
        pass.depthAttachment.clearDepth = 1;
    }
    pass.colorAttachments[0].resolveTexture = result;
    return pass;
}
// A picture in memory instead of a window's.
- (id<MTLTexture>)pictureWithWidth:(NSUInteger)width height:(NSUInteger)height {
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:Color width:width height:height mipmapped:NO];
    d.usage = MTLTextureUsageRenderTarget;
    d.storageMode = MTLStorageModeShared;
    return [_device newTextureWithDescriptor:d];
}
- (void)encode:(id<MTLRenderCommandEncoder>)e draws:(const SceneDraw *)draws count:(size_t)count
         views:(const SceneView *)views count:(size_t)viewCount width:(NSUInteger)width height:(NSUInteger)height {
    [e setFragmentSamplerState:tiled atIndex:0];
    [e setFragmentSamplerState:edge atIndex:1];
    [e setFrontFacingWinding:MTLWindingClockwise];
    size_t shown = viewCount;
    for (size_t i = 0; i < count; i++) {
        const SceneDraw *d = draws + i;
        if (d->view >= viewCount) continue;
        if (d->view != shown) {
            shown = d->view;
            const SceneView *view = views + shown;
            // Each view has its own part of the depth range.
            double near = viewCount - 1 - shown;
            [e setViewport:(MTLViewport){view->area[0], view->area[1], view->area[2], view->area[3],
                                         near / viewCount, (near + 1) / viewCount}];
            [e setVertexBytes:view length:sizeof *view atIndex:1];
            [e setFragmentBytes:view length:sizeof *view atIndex:1];
        }
        id<MTLBuffer> mesh = d->buffer ? buffers[@(d->buffer)] : moving[turn];
        if (!mesh || !d->count || d->blend >= Blends) continue;
        if ((d->first + (NSUInteger)d->count) * sizeof(SceneVertex) > mesh.length) continue;
        MTLScissorRect clip = {0, 0, width, height};
        if (d->clip[2] > 0) {
            clip.x = fmin(fmax(d->clip[0], 0), width);
            clip.y = fmin(fmax(d->clip[1], 0), height);
            clip.width = fmax(fmin(d->clip[2], width) - clip.x, 0);
            clip.height = fmax(fmin(d->clip[3], height) - clip.y, 0);
            if (!clip.width || !clip.height) continue;
        }
        BOOL flat = (d->mode & (Screen | OnTop)) != 0;
        [e setScissorRect:clip];
        [e setRenderPipelineState:pipelines[d->blend]];
        [e setDepthStencilState:depths[!flat && !(d->mode & (NoDepth | SameDepth)) && d->blend == Opaque]
                                      [flat ? 0 : d->mode & SameDepth ? 2 : 1]];
        [e setCullMode:d->mode & (TwoSided | Screen) ? MTLCullModeNone : MTLCullModeBack];
        [e setVertexBuffer:mesh offset:d->first * sizeof(SceneVertex) atIndex:0];
        [e setVertexBytes:d length:sizeof *d atIndex:2];
        [e setFragmentBytes:d length:sizeof *d atIndex:2];
        [e setFragmentTexture:(d->texture ? textures[@(d->texture)] : nil) ?: white atIndex:0];
        [e setFragmentTexture:(d->light ? textures[@(d->light)] : nil) ?: white atIndex:1];
        [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:d->count];
    }
}
@end

@interface GameView : MTKView <NSWindowDelegate, NSApplicationDelegate>
@end
@implementation GameView {
    @public SceneRenderer *renderer;
    Speaker *speaker;
    SceneGame game;
    CFTimeInterval last;
    BOOL captured, hidden, shows[SceneShown];
    // Pixels across the whole screen, or 0 for as many as macOS uses.
    int32_t across;
    // What the window gets once it is no longer full.
    NSSize wished;
}
- (BOOL)isFull { return (self.window.styleMask & NSWindowStyleMaskFullScreen) != 0; }
// How many pixels to draw. The height follows from the shape of the screen, so
// that nothing gets stretched, and macOS enlarges the picture.
- (void)measure {
    NSSize points = self.bounds.size, size = [self convertSizeToBacking:points];
    if (points.width < 1 || points.height < 1) return;
    if (self.isFull && across > 0) size = NSMakeSize(across, round(across * points.height / points.width));
    if (!CGSizeEqualToSize(size, self.drawableSize)) self.drawableSize = size;
}
- (void)setFrameSize:(NSSize)size { [super setFrameSize:size]; [self measure]; }
- (void)viewDidChangeBackingProperties { [super viewDidChangeBackingProperties]; [self measure]; }
- (void)fit {
    if (wished.width > 0) [self.window setContentSize:[self convertSizeFromBacking:wished]];
    wished = NSZeroSize;
}
// The player can also use the green button.
- (void)tellFull {
    [self measure];
    SceneEvent e = {SceneFull, 0, self.isFull, 0, 0, 0};
    if (!self.paused) game.event(game.context, &e);
}
- (void)windowDidEnterFullScreen:(NSNotification *)note { [self tellFull]; }
- (void)windowDidExitFullScreen:(NSNotification *)note { [self fit]; [self tellFull]; }
- (BOOL)acceptsFirstResponder { return YES; }
// Let the game go on until now. NULL if there is nothing to draw.
- (const SceneFrame *)step {
    CFTimeInterval now = CACurrentMediaTime();
    double passed = last ? now - last : 0;
    last = now;
    CGSize size = self.drawableSize;
    if (size.width < 1 || size.height < 1) return NULL;
    const SceneFrame *f = game.frame(game.context, passed, size.width, size.height);
    [renderer load:f];
    [speaker play:&f->sound];
    if (f->quit) { [self.window performClose:nil]; return NULL; }
    [self capture:f->captureMouse && self.window.isKeyWindow];
    return f;
}
// A hidden window gets no pictures, but others may play on this server.
- (void)stepHidden {
    if (CACurrentMediaTime() - last > 0.1) hidden = YES;
    if (hidden && !self.paused) [self step];
}
- (void)tell:(uint32_t)part time:(double)milliseconds {
    SceneEvent e = {SceneTime, part, 0, 0, milliseconds, 0};
    game.event(game.context, &e);
}
- (void)drawRect:(NSRect)rect {
    hidden = NO;
    CFTimeInterval start = CACurrentMediaTime();
    const SceneFrame *f = [self step];
    if (!f) return;
    CFTimeInterval work = CACurrentMediaTime() - start;
    // This can wait for the screen.
    id<CAMetalDrawable> drawable = self.currentDrawable;
    if (!drawable) return;
    start = CACurrentMediaTime();
    id<MTLCommandBuffer> commands = [renderer draw:f into:drawable.texture];
    [commands presentDrawable:drawable];
    [commands commit];
    work += CACurrentMediaTime() - start - renderer->waited;
    [self tell:SceneProcessor time:work * 1000];
    for (NSNumber *time in [renderer takeFinished]) [self tell:SceneGraphics time:time.doubleValue];
}
// While the mouse turns the view, the pointer is hidden and stays put.
- (void)capture:(BOOL)on {
    if (on == captured) return;
    if (CGAssociateMouseAndMouseCursorPosition(!on) != kCGErrorSuccess) return;
    captured = on;
    if (on) {
        // A click must not land in another window.
        NSPoint p = [self.window convertPointToScreen:NSMakePoint(NSMidX(self.bounds), NSMidY(self.bounds))];
        CGWarpMouseCursorPosition(CGPointMake(p.x, NSMaxY(NSScreen.screens.firstObject.frame) - p.y));
        [NSCursor hide];
    } else [NSCursor unhide];
}
- (void)send:(uint32_t)kind code:(uint32_t)code down:(BOOL)down event:(NSEvent *)event x:(float)x y:(float)y {
    SceneEvent e = {kind, code, down, (uint32_t)(event.modifierFlags >> 16), x, y};
    game.event(game.context, &e);
}
- (void)keyDown:(NSEvent *)event {
    if (!event.isARepeat) [self send:SceneKey code:event.keyCode down:YES event:event x:0 y:0];
    NSString *text = event.characters;
    for (NSUInteger i = 0; i < text.length; i++) [self send:SceneText code:[text characterAtIndex:i] down:YES event:event x:0 y:0];
}
- (void)showFiles:(id)sender { [NSWorkspace.sharedWorkspace openURL:[NSURL fileURLWithPath:NSFileManager.defaultManager.currentDirectoryPath]]; }
- (void)quit:(id)sender { [self.window performClose:nil]; }
// The tag of an item says what it shows.
- (void)toggle:(NSMenuItem *)item {
    shows[item.tag] = !shows[item.tag];
    SceneEvent e = {SceneShow, (uint32_t)item.tag, shows[item.tag], 0, 0, 0};
    game.event(game.context, &e);
}
- (void)choose:(NSMenuItem *)item {
    SceneEvent e = {SceneChoice, (uint32_t)item.tag, 0, 0, 0, 0};
    game.event(game.context, &e);
}
- (BOOL)validateMenuItem:(NSMenuItem *)item {
    if (item.action == @selector(toggle:))
        item.state = shows[item.tag] ? NSControlStateValueOn : NSControlStateValueOff;
    return YES;
}
- (void)keyUp:(NSEvent *)event { [self send:SceneKey code:event.keyCode down:NO event:event x:0 y:0]; }
- (void)flagsChanged:(NSEvent *)event {
    // The left and right keys each have their own bit.
    static const struct { unsigned short key; NSUInteger bit; } keys[] = {
        {56, 0x2}, {60, 0x4}, {59, 0x1}, {62, 0x2000}, {58, 0x20}, {61, 0x40}, {55, 0x8}, {54, 0x10}};
    for (int i = 0; i < 8; i++) if (keys[i].key == event.keyCode)
        [self send:SceneKey code:event.keyCode down:(event.modifierFlags & keys[i].bit) != 0 event:event x:0 y:0];
}
- (void)moved:(NSEvent *)event {
    if (captured) { [self send:SceneMotion code:1 down:NO event:event x:event.deltaX y:event.deltaY]; return; }
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    NSSize points = self.bounds.size, size = self.drawableSize;
    [self send:SceneMotion code:0 down:NO event:event x:p.x / points.width * size.width
             y:(1 - p.y / points.height) * size.height];
}
- (void)button:(NSEvent *)event down:(BOOL)down {
    if (!captured) [self moved:event];
    [self send:SceneButton code:(uint32_t)event.buttonNumber down:down event:event x:0 y:0];
}
- (void)mouseMoved:(NSEvent *)e { [self moved:e]; }
- (void)mouseDragged:(NSEvent *)e { [self moved:e]; }
- (void)rightMouseDragged:(NSEvent *)e { [self moved:e]; }
- (void)otherMouseDragged:(NSEvent *)e { [self moved:e]; }
- (void)mouseDown:(NSEvent *)e { [self button:e down:YES]; }
- (void)mouseUp:(NSEvent *)e { [self button:e down:NO]; }
- (void)rightMouseDown:(NSEvent *)e { [self button:e down:YES]; }
- (void)rightMouseUp:(NSEvent *)e { [self button:e down:NO]; }
- (void)otherMouseDown:(NSEvent *)e { [self button:e down:YES]; }
- (void)otherMouseUp:(NSEvent *)e { [self button:e down:NO]; }
- (void)scrollWheel:(NSEvent *)e { [self send:SceneWheel code:0 down:NO event:e x:e.scrollingDeltaX y:e.scrollingDeltaY]; }
- (void)windowDidResignKey:(NSNotification *)note {
    [self capture:NO];
    SceneEvent e = {SceneFocus, 0, 0, 0, 0, 0};
    game.event(game.context, &e);
}
// The Dock and a logout end programs at once, before anything is saved.
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)app {
    [self.window performClose:nil];
    return NSTerminateCancel;
}
- (void)windowWillClose:(NSNotification *)note {
    self.paused = YES;
    [self capture:NO];
    [speaker stop];
    [NSApp stop:nil];
    // The run loop only notices after another event.
    [NSApp postEvent:[NSEvent otherEventWithType:NSEventTypeApplicationDefined location:NSZeroPoint modifierFlags:0
        timestamp:0 windowNumber:0 context:nil subtype:0 data1:0 data2:0] atStart:NO];
}
@end

// The mouse is often captured during a game, so everything here needs a key.
static NSMenu *mainMenu(NSString *title, GameView *view) {
    NSMenu *bar = [NSMenu new];
    // macOS shows the first one under the name of the program.
    NSMenu *program = [[NSMenu alloc] initWithTitle:title];
    // Mods, scripts and recordings of players go there.
    [program addItemWithTitle:@"Show Files in Finder" action:@selector(showFiles:) keyEquivalent:@""].target = view;
    [program addItem:NSMenuItem.separatorItem];
    [program addItemWithTitle:[@"Quit " stringByAppendingString:title] action:@selector(quit:) keyEquivalent:@"q"].target = view;
    NSMenu *diagnostics = [[NSMenu alloc] initWithTitle:@"Diagnostics"];
    NSString *names[] = {@"Show FPS", @"Show Frame Times"}, *keys[] = {@"f", @"t"};
    for (int i = 0; i < SceneShown; i++) {
        NSMenuItem *item = [diagnostics addItemWithTitle:names[i] action:@selector(toggle:) keyEquivalent:keys[i]];
        item.target = view;
        item.tag = i;
    }
    for (NSMenu *menu in @[program, diagnostics])
        [bar addItemWithTitle:menu.title action:nil keyEquivalent:@""].submenu = menu;
    return bar;
}

int scene_run(const char *shader, const char *title, const SceneGame *game) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        SceneRenderer *renderer = [[SceneRenderer alloc] initWithShader:@(shader)];
        if (!renderer) return 1;
        NSRect rect = NSMakeRect(0, 0, 1280, 800);
        GameView *view = [[GameView alloc] initWithFrame:rect device:renderer.device];
        view.colorPixelFormat = Color;
        view.autoResizeDrawable = NO;
        view.preferredFramesPerSecond = NSScreen.mainScreen.maximumFramesPerSecond;
        view->renderer = renderer;
        view->game = *game;
        view->speaker = [Speaker new];
        SceneGame told = *game;
        view->speaker.musicEnded = ^{
            SceneEvent e = {SceneMusicEnd, 0, 0, 0, 0, 0};
            told.event(told.context, &e);
        };
        NSWindow *window = [[NSWindow alloc] initWithContentRect:rect
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable
            backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.contentView = view;
        window.delegate = view;
        window.acceptsMouseMovedEvents = YES;
        window.title = @(title);
        NSApp.mainMenu = mainMenu(window.title, view);
        NSApp.delegate = view;
        [window center];
        [window makeKeyAndOrderFront:nil];
        [window makeFirstResponder:view];
        [NSApp activate];
        // Without this macOS slows down programs that nobody sees.
        id<NSObject> awake = [NSProcessInfo.processInfo beginActivityWithOptions:NSActivityUserInitiatedAllowingIdleSystemSleep reason:@"A game is running"];
        NSTimer *hidden = [NSTimer scheduledTimerWithTimeInterval:1. / 30 target:view selector:@selector(stepHidden) userInfo:nil repeats:YES];
        [NSApp run];
        [hidden invalidate];
        [NSProcessInfo.processInfo endActivity:awake];
        window.delegate = nil;
        NSApp.delegate = nil;
    }
    return 0;
}

static GameView *openView(void) {
    for (NSWindow *window in NSApp.windows)
        if ([window.contentView isKindOfClass:GameView.class]) return (GameView *)window.contentView;
    return nil;
}

// A menu of the game stands before the last one. The items are lines of a text.
void scene_menu(const char *title, const char *items, int32_t chosen) {
    GameView *view = openView();
    NSMenu *bar = NSApp.mainMenu;
    if (!view || !bar) return;
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@(title)];
    for (NSString *name in [@(items) componentsSeparatedByString:@"\n"]) {
        NSInteger i = menu.numberOfItems;
        NSMenuItem *item = [menu addItemWithTitle:name action:@selector(choose:)
            keyEquivalent:[NSString stringWithFormat:@"%ld", (long)i + 1]];
        item.target = view;
        item.tag = i;
        item.state = i == chosen ? NSControlStateValueOn : NSControlStateValueOff;
    }
    // The first menu is that of the program.
    NSInteger old = [bar indexOfItemWithTitle:menu.title];
    if (old > 0) [bar removeItemAtIndex:old];
    [bar insertItemWithTitle:menu.title action:nil keyEquivalent:@"" atIndex:bar.numberOfItems - 1].submenu = menu;
}

// Give the open window another size in pixels, or the whole screen.
void scene_mode(int32_t width, int32_t height, int32_t full) {
    GameView *view = openView();
    if (!view) return;
    if (full) view->across = width;
    else view->wished = NSMakeSize(width, height);
    // A window only takes another size once it is one.
    if (view.isFull != (full != 0)) [view.window toggleFullScreen:nil];
    else if (!full) [view fit];
    [view measure];
}

// The screen with the window: its pixels, those that a full window gets, and
// the sizes that macOS knows for it. The result is how many of those there are.
int scene_screen(int32_t *whole, int32_t *open, int32_t *sizes, int32_t most) {
    // Tests run many games at once, and macOS answers only the main thread.
    if (!NSThread.isMainThread) return 0;
    NSScreen *screen = openView().window.screen ?: NSScreen.mainScreen;
    if (!screen) return 0;
    double scale = screen.backingScaleFactor;
    NSSize size = screen.frame.size;
    whole[0] = open[0] = (int32_t)(size.width * scale);
    whole[1] = (int32_t)(size.height * scale);
    // Nothing is drawn beside the camera.
    open[1] = (int32_t)((size.height - screen.safeAreaInsets.top) * scale);
    CGDirectDisplayID display = [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
    NSDictionary *all = @{(__bridge id)kCGDisplayShowDuplicateLowResolutionModes: @YES};
    NSArray *modes = CFBridgingRelease(CGDisplayCopyAllDisplayModes(display, (__bridge CFDictionaryRef)all));
    int count = 0;
    for (id one in modes) {
        CGDisplayModeRef mode = (__bridge CGDisplayModeRef)one;
        int32_t both[2][2] = {{(int32_t)CGDisplayModeGetWidth(mode), (int32_t)CGDisplayModeGetHeight(mode)},
                              {(int32_t)CGDisplayModeGetPixelWidth(mode), (int32_t)CGDisplayModeGetPixelHeight(mode)}};
        for (int i = 0; i < 2 && count < most; i++, count++) memcpy(sizes + 2 * count, both[i], sizeof both[i]);
    }
    return count;
}

// Draw one picture into memory as RGBA, without a window.
int scene_picture(const char *shader, const SceneFrame *f, uint32_t width, uint32_t height, uint8_t *pixels) {
    @autoreleasepool {
        SceneRenderer *renderer = [[SceneRenderer alloc] initWithShader:@(shader)];
        if (!renderer) return 1;
        id<MTLTexture> result = [renderer pictureWithWidth:width height:height];
        [renderer load:f];
        id<MTLCommandBuffer> commands = [renderer draw:f into:result];
        [commands commit];
        [commands waitUntilCompleted];
        if (commands.status != MTLCommandBufferStatusCompleted) return 2;
        [result getBytes:pixels bytesPerRow:width * 4 fromRegion:MTLRegionMake2D(0, 0, width, height) mipmapLevel:0];
        for (size_t i = 0; i < (size_t)width * height * 4; i += 4) {
            uint8_t blue = pixels[i];
            pixels[i] = pixels[i + 2];
            pixels[i + 2] = blue;
            pixels[i + 3] = 255;
        }
    }
    return 0;
}

// Time a game without a window. For each picture the result gets the milliseconds of
// the game, of loading, of listing the draws for the graphics card, of that card and
// of the sound, which nobody hears.
int scene_time(const char *shader, const SceneGame *game, double seconds, uint32_t width, uint32_t height,
               uint32_t count, double *result) {
    SceneRenderer *renderer = [[SceneRenderer alloc] initWithShader:@(shader)];
    if (!renderer) return 1;
    Speaker *speaker = [Speaker new];
    if (speaker.works) [speaker mute];
    id<MTLTexture> picture = [renderer pictureWithWidth:width height:height];
    for (uint32_t i = 0; i < count; i++) @autoreleasepool {
        double *times = result + i * 5;
        CFTimeInterval start = CACurrentMediaTime();
        const SceneFrame *f = game->frame(game->context, seconds, width, height);
        CFTimeInterval played = CACurrentMediaTime();
        [renderer load:f];
        CFTimeInterval loaded = CACurrentMediaTime();
        [speaker play:&f->sound];
        CFTimeInterval sounded = CACurrentMediaTime();
        id<MTLCommandBuffer> commands = [renderer draw:f into:picture];
        [commands commit];
        CFTimeInterval listed = CACurrentMediaTime();
        [commands waitUntilCompleted];
        times[0] = (played - start) * 1000;
        times[1] = (loaded - played) * 1000;
        times[2] = (listed - sounded) * 1000;
        times[3] = (commands.GPUEndTime - commands.GPUStartTime) * 1000;
        times[4] = (sounded - loaded) * 1000;
        if (commands.status != MTLCommandBufferStatusCompleted) return 2;
    }
    [speaker stop];
    return 0;
}

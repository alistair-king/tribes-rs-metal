// Borrowed for the duration of show_terrain, like the simulation callback.
typedef struct {
    const char *name, *armour;
    uint32_t packKind;
    uint32_t pack[2];
} LoadoutInfo;

typedef int (*InventoryEvent)(void *,void *,unsigned,int,int,unsigned char *,unsigned *);
enum { InventoryOpen, InventoryHover, InventoryClick, InventoryMove, InventoryScroll,
       InventoryKey, InventoryAccept, InventoryEscape, InventoryDismiss };

@interface LoadoutPanel : NSView {
    AVAudioPlayer *sounds[5];
}
- (void)loadSounds:(const Asset *)assets;
- (void)feedback:(unsigned)events;
@property const LoadoutInfo *items;
@property NSInteger active, queued;
@property void *screen;
@property InventoryEvent input;
@property (strong) NSBitmapImageRep *bitmap;
@end

@implementation LoadoutPanel
- (void)loadSounds:(const Asset *)assets {
    for (unsigned i=0;i<5;i++) {
        NSData *data=[NSData dataWithBytes:assets[i].bytes length:assets[i].len];
        sounds[i]=[[AVAudioPlayer alloc] initWithData:data error:nil];
        sounds[i].numberOfLoops=assets[i].looping ? -1 : 0;
        sounds[i].volume=assets[i].volume;
    }
}
- (void)feedback:(unsigned)events {
    for (unsigned i=0;i<5;i++) {
        if (events&(1u<<(8+i))) [sounds[i] stop];
        if (events&(1u<<i)) { sounds[i].currentTime=0; [sounds[i] play]; }
    }
}
- (NSView *)hitTest:(NSPoint)p { return nil; }
- (void)drawRect:(NSRect)dirty {
    CGFloat scale=MIN(1,MIN(NSWidth(self.bounds)/640,NSHeight(self.bounds)/480));
    NSRect rect=NSMakeRect(NSMidX(self.bounds)-320*scale,NSMidY(self.bounds)-240*scale,640*scale,480*scale);
    NSGraphicsContext.currentContext.imageInterpolation=NSImageInterpolationNone;
    [_bitmap drawInRect:rect fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
              fraction:1 respectFlipped:NO hints:nil];
}
@end

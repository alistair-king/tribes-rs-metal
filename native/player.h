#import <AVFoundation/AVFoundation.h>

typedef struct { const unsigned char *bytes; size_t len; } Asset;
typedef struct {
    float eye[3], speed, energy;
    int grounded, jetting;
    float pitch, health, cooldown, respawn;
    unsigned ammo, events;
    unsigned weapon;
    float angle, cycle, effects[40][8];
} PlayerFrame;

@interface PlayerOverlay : NSView {
    NSImage *images[10];
    AVAudioPlayer *sounds[23];
    PlayerFrame status;
    double nextStep;
    int foot;
}
- (void)loadAssets:(const Asset *)assets;
- (void)update:(PlayerFrame)state skiing:(BOOL)ski;
- (void)silence;
@end

@implementation PlayerOverlay
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (void)loadAssets:(const Asset *)assets {
    for (int i=0;i<33;i++) {
        NSData *data = [NSData dataWithBytes:assets[i].bytes length:assets[i].len];
        if (i<10) {
            images[i] = [[NSImage alloc] initWithData:data];
            continue;
        }
        NSError *error = nil;
        AVAudioPlayer *player = [[AVAudioPlayer alloc] initWithData:data error:&error];
        if (!player) { NSLog(@"Player audio %d: %@", i-10, error); continue; }
        player.volume = i>=16 && i<20 ? 0.24 : 0.55;
        if (i==16 || i==17) player.numberOfLoops = -1;
        [player prepareToPlay];
        sounds[i-10] = player;
    }
}
- (void)silence {
    for (int i=0;i<23;i++) [sounds[i] stop];
}
- (void)play:(int)i {
    sounds[i].currentTime = 0;
    [sounds[i] play];
}
- (void)update:(PlayerFrame)s skiing:(BOOL)ski {
    BOOL alive = s.health>0;
    // Fire and reload follow the equipped weapon. Impacts can arrive
    // after a switch and carry their own sound events.
    if (s.weapon!=status.weapon && s.weapon) [self play:s.weapon==1 ? 11 : 17];
    if (s.events & 128) { [sounds[14] stop]; [self play:12]; }
    if (s.events & 256) { [sounds[12] stop]; [self play:14]; }
    if (s.events & 1) [self play:s.weapon==0 ? 0 : s.weapon==1 ? 13 : 18];
    if (s.events & 2) [self play:s.weapon==0 ? 1 : 19];
    if (s.events & 4) [self play:2];
    if (s.events & 8) [self play:s.weapon==0 ? 3 : s.weapon==1 ? 15 : 20];
    if (s.events & 16) [self play:4];
    if (s.events & 32) [self play:5];
    if (s.events & 512) [self play:16];
    if (s.events & 1024) [self play:21];
    if (s.events & 2048) [self play:22];
    if (s.events & 64) [self play:10];
    BOOL sliding = ski && s.grounded && s.speed>3;
    for (int i=6;i<=7;i++) {
        BOOL active = alive && (i==6 ? s.jetting : sliding);
        if (active && !sounds[i].playing) [sounds[i] play];
        if (!active && sounds[i].playing) [sounds[i] stop];
    }
    double now = CACurrentMediaTime();
    if (alive && !sliding && s.grounded && s.speed>1 && now>=nextStep) {
        [self play:8+foot];
        foot ^= 1;
        nextStep = now + fmax(0.19, fmin(0.5, 3.2/s.speed));
    }
    if (s.weapon!=status.weapon || s.ammo!=status.ammo || s.health!=status.health || (int)s.energy!=(int)status.energy ||
        (int)(s.cooldown*20)!=(int)(status.cooldown*20) || s.respawn!=status.respawn)
        self.needsDisplay = YES;
    status=s;
}
- (void)drawRect:(NSRect)rect {
    CGFloat cx=NSMidX(self.bounds), cy=NSMidY(self.bounds);
    NSDictionary *style=@{NSFontAttributeName:[NSFont monospacedDigitSystemFontOfSize:16 weight:NSFontWeightBold],
                          NSForegroundColorAttributeName:NSColor.whiteColor};
    if (status.health<=0) {
        [[NSColor colorWithRed:0.18 green:0.01 blue:0.01 alpha:0.55] setFill];
        NSRectFill(self.bounds);
        NSString *msg=[NSString stringWithFormat:@"Respawning in %.1f", fmax(0,status.respawn)];
        [msg drawAtPoint:NSMakePoint(cx-[msg sizeWithAttributes:style].width/2,cy) withAttributes:style];
        return;
    }
    NSImage *reticle=images[status.weapon ? 7+status.weapon : 0];
    NSSize size=reticle.size;
    CGFloat scale=96/fmax(1,fmax(size.width,size.height));
    [reticle drawInRect:NSMakeRect(cx-size.width*scale/2,cy-size.height*scale/2,
                                   size.width*scale,size.height*scale)];
    [[NSColor colorWithWhite:0.05 alpha:0.75] setFill];
    NSRectFill(NSMakeRect(cx-2,cy-2,4,4));
    [NSColor.whiteColor setFill];
    NSRectFill(NSMakeRect(cx-1,cy-1,2,2));
    for (int i=0;i<2;i++) {
        CGFloat x=24+i*35, y=61;
        float fraction=i ? status.energy/60 : status.health;
        [[NSColor colorWithWhite:0.04 alpha:0.77] setFill];
        NSRectFill(NSMakeRect(x,y,20,110));
        [(i ? NSColor.systemCyanColor : fraction<0.3 ? NSColor.systemRedColor : NSColor.systemGreenColor) setFill];
        NSRectFill(NSMakeRect(x+3,y+3,14,104*fraction));
        [images[1+i] drawInRect:NSMakeRect(x,y,20,110) fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:0.68];
        [images[3+i] drawInRect:NSMakeRect(x-2,y-29,24,24)];
    }
    CGFloat x=NSWidth(self.bounds)-126;
    [[NSColor colorWithWhite:0.05 alpha:0.78] setFill];
    NSRectFill(NSMakeRect(x,55,106,52));
    [images[5+status.weapon] drawInRect:NSMakeRect(x+8,65,36,36)];
    [[NSString stringWithFormat:@"%02u",status.ammo] drawAtPoint:NSMakePoint(x+61,74) withAttributes:style];
    [NSColor.systemCyanColor setFill];
    NSRectFill(NSMakeRect(x,55,status.ammo ? 106*(1-status.cooldown/status.cycle) : 0,3));
}
@end

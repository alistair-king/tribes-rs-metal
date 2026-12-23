// A modal keyboard map with a transparent, mouse-pass-through HUD layer.
typedef struct {
    const unsigned char *data;
    size_t len, rect[4];
} RadioResult;
typedef unsigned (*RadioInput)(void *, void *, unsigned, unsigned char, RadioResult *);

typedef struct {
    const unsigned char *bytes;
    size_t len;
    unsigned sender;
    float pitch;
} ReplayCall;

@interface RadioPanel : NSView
@property(nonatomic) void *context;
@property(nonatomic) void *desktop;
@property(nonatomic) unsigned openKey;
@property(nonatomic) RadioInput input;
- (BOOL)consume:(NSEvent *)event enabled:(BOOL)enabled;
- (void)resetRadio;
- (void)recorded:(ReplayCall)call;
- (void)stopRecordingVoices;
@end

@implementation RadioPanel {
    unsigned page;
    NSBitmapImageRep *bitmap;
    NSPoint offset;
    AVAudioPlayer *speech;
    NSMutableDictionary<NSNumber *,AVAudioPlayer *> *speakers;
    NSMutableIndexSet *consumed;
}
- (NSView *)hitTest:(NSPoint)p { return nil; }
- (void)stopRecordingVoices {
    for (AVAudioPlayer *player in speakers.allValues) [player stop];
    [speakers removeAllObjects];
}
- (void)recorded:(ReplayCall)call {
    // The chat script stops a previous line from the same sender only.
    if (!speakers) speakers=[NSMutableDictionary dictionary];
    for (NSNumber *key in speakers.allKeys)
        if (!speakers[key].playing) [speakers removeObjectForKey:key];
    NSNumber *sender=@(call.sender);
    [speakers[sender] stop];
    NSMutableData *wav=[NSMutableData dataWithBytes:call.bytes length:call.len];
    // AL_PITCH changes speed and pitch together. Retag the temporary PCM
    // copy's sample rate and byte rate without touching the shared clip.
    if (call.pitch!=1 && call.len>=44) {
        uint32_t rates[2];
        memcpy(rates,call.bytes+24,sizeof(rates));
        for(int i=0;i<2;i++) rates[i]=(uint32_t)lround(rates[i]*call.pitch);
        [wav replaceBytesInRange:NSMakeRange(24,sizeof(rates)) withBytes:rates];
    }
    NSError *error=nil;
    AVAudioPlayer *line=[[AVAudioPlayer alloc] initWithData:wav error:&error];
    if ([line play]) speakers[sender]=line;
    else NSLog(@"Recorded radio failed %@",error);
}
- (void)resetRadio {
    [self stopRecordingVoices];
    page=0;
    self.hidden=YES;
    [speech stop];
    [consumed removeAllIndexes];
}
- (void)drawRect:(NSRect)dirty {
    if (!bitmap) return;
    CGFloat scale=fmin(1,fmin(NSWidth(self.bounds)/640,NSHeight(self.bounds)/480));
    // ChatMenuHud uses vertical sizing "top", leaving the bottom margin fixed.
    NSRect dest=NSMakeRect(offset.x*scale,offset.y*scale,bitmap.pixelsWide*scale,bitmap.pixelsHigh*scale);
    [bitmap drawInRect:dest fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
        fraction:1 respectFlipped:NO hints:nil];
}
- (BOOL)consume:(NSEvent *)event enabled:(BOOL)enabled {
    if (!self.context) return NO;
    if (!enabled) {
        page=0;
        self.hidden=YES;
        return NO;
    }
    if (event.isARepeat) return page || [consumed containsIndex:event.keyCode];
    [consumed removeIndex:event.keyCode];
    if (event.modifierFlags & (NSEventModifierFlagCommand|NSEventModifierFlagControl|NSEventModifierFlagOption)) return NO;
    NSString *chars=event.charactersIgnoringModifiers.lowercaseString;
    unichar key=chars.length==1 ? [chars characterAtIndex:0] : 0;
    if (!page && key!=self.openKey) return NO;
    if (!consumed) consumed=[NSMutableIndexSet indexSet];
    [consumed addIndex:event.keyCode];
    RadioResult result={0};
    page=self.input(self.desktop,self.context,page,key<128 ? key : 0,&result);
    self.hidden=!page;
    if (page) {
        size_t w=result.rect[2], h=result.rect[3];
        bitmap=[[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:w pixelsHigh:h
            bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
            bytesPerRow:w*4 bitsPerPixel:32];
        if (!bitmap) { [self resetRadio]; return YES; }
        memcpy(bitmap.bitmapData,result.data,result.len);
        offset=NSMakePoint(result.rect[0],480.0-result.rect[1]-h);
        self.needsDisplay=YES;
    } else if (result.len) {
        NSData *wav=[NSData dataWithBytes:result.data length:result.len];
        [speech stop];
        NSError *error=nil;
        speech=[[AVAudioPlayer alloc] initWithData:wav error:&error];
        if (![speech play]) NSLog(@"Radio playback failed %@",error);
    }
    return YES;
}
@end

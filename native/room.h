// Use the shared effects bus only for missions with scripted rooms.
// Ordinary maps and unavailable audio engines retain AVAudioPlayer playback.
@interface GameVoice : NSObject
@property(nonatomic) NSInteger numberOfLoops;
@property(nonatomic) float volume, pan;
@property(nonatomic,readonly) BOOL playing;
- (void)play;
- (void)stop;
@end

@implementation GameVoice {
    AVAudioPlayer *direct;
    AVAudioPlayerNode *node;
    AVAudioPCMBuffer *clip;
}
- (instancetype)initWithData:(NSData *)data engine:(AVAudioEngine *)engine bus:(AVAudioMixerNode *)bus {
    if (!(self=[super init])) return nil;
    if (!engine) {
        NSError *error=nil;
        direct=[[AVAudioPlayer alloc] initWithData:data error:&error];
        if (!direct) { NSLog(@"Audio load: %@",error); return nil; }
        [direct prepareToPlay];
        return self;
    }
    // Rust expands IMA ADPCM. The supplied PCM clips are mono 22050 Hz.
    const uint8_t *b=data.bytes;
    if (data.length<44 || memcmp(b,"RIFF",4) || memcmp(b+8,"WAVEfmt ",8)) return nil;
    uint16_t encoding,channels,bits;
    uint32_t rate;
    memcpy(&encoding,b+20,2);
    memcpy(&channels,b+22,2);
    memcpy(&rate,b+24,4);
    memcpy(&bits,b+34,2);
    if (encoding!=1 || channels!=1 || rate!=22050 || (bits!=8 && bits!=16)) return nil;
    size_t stride=bits/8;
    for (size_t at=12;at+8<=data.length;) {
        uint32_t size;
        memcpy(&size,b+at+4,4);
        if (size>data.length-at-8) return nil;
        if (!memcmp(b+at,"data",4)) {
            if (!size || size%stride) return nil;
            AVAudioFormat *format=[[AVAudioFormat alloc] initStandardFormatWithSampleRate:rate channels:1];
            clip=[[AVAudioPCMBuffer alloc] initWithPCMFormat:format frameCapacity:size/stride];
            if (!clip) return nil;
            clip.frameLength=clip.frameCapacity;
            float *out=clip.floatChannelData[0];
            const uint8_t *pcm=b+at+8;
            for (unsigned i=0;i<clip.frameLength;i++) {
                if (stride==1) out[i]=(pcm[i]-128)/128.f;
                else {
                    int16_t sample;
                    memcpy(&sample,pcm+2*i,2);
                    out[i]=sample/32768.f;
                }
            }
            node=[AVAudioPlayerNode new];
            [engine attachNode:node];
            [engine connect:node to:bus format:format];
            return self;
        }
        at+=8+(size_t)size+(size&1);
    }
    return nil;
}
- (void)setVolume:(float)v { _volume=v; if (node) node.volume=v; else direct.volume=v; }
- (void)setPan:(float)p { _pan=p; if (node) node.pan=p; else direct.pan=p; }
- (BOOL)playing {
    if (!node) return direct.playing;
    if (!node.playing || _numberOfLoops<0) return node.playing;
    AVAudioTime *time=node.lastRenderTime;
    return !time || [node playerTimeForNodeTime:time].sampleTime<clip.frameLength;
}
- (void)play {
    if (node) {
        [node stop];
        [node scheduleBuffer:clip atTime:nil options:_numberOfLoops<0 ? AVAudioPlayerNodeBufferLoops : 0 completionHandler:nil];
        [node play];
    } else {
        direct.numberOfLoops=_numberOfLoops;
        direct.currentTime=0;
        [direct play];
    }
}
- (void)stop { if (node) [node stop]; else [direct stop]; }
@end

@interface RoomMixer : NSObject
@property(nonatomic,readonly) AVAudioEngine *engine;
@property(nonatomic,readonly) AVAudioMixerNode *bus;
- (instancetype)initWithLevel:(float)level;
- (void)setWater:(float)amount stone:(float)stone hall:(float)hall;
@end

@implementation RoomMixer {
    AVAudioUnitEQ *eq;
    AVAudioUnitReverb *reverb, *chamber, *auditorium;
    float level, last;
}
- (instancetype)initWithLevel:(float)amount {
    if (!(self=[super init])) return nil;
    level=amount;
    last=-1;
    _engine=[AVAudioEngine new];
    _bus=[AVAudioMixerNode new];
    eq=[[AVAudioUnitEQ alloc] initWithNumberOfBands:1];
    eq.bands[0].filterType=AVAudioUnitEQFilterTypeHighShelf;
    eq.bands[0].frequency=1000;
    eq.bands[0].bypass=NO;
    reverb=[AVAudioUnitReverb new];
    [reverb loadFactoryPreset:AVAudioUnitReverbPresetSmallRoom];
    // Keep presets loaded to avoid rebuilding the graph in doorways.
    chamber=[AVAudioUnitReverb new];
    [chamber loadFactoryPreset:AVAudioUnitReverbPresetMediumChamber];
    auditorium=[AVAudioUnitReverb new];
    [auditorium loadFactoryPreset:AVAudioUnitReverbPresetMediumHall];
    [_engine attachNode:chamber];
    [_engine attachNode:auditorium];
    [_engine attachNode:_bus];
    [_engine attachNode:eq];
    [_engine attachNode:reverb];
    AVAudioMixerNode *output=_engine.mainMixerNode;
    double rate=[output outputFormatForBus:0].sampleRate;
    if (rate<=0) return nil;
    AVAudioFormat *stereo=[[AVAudioFormat alloc] initStandardFormatWithSampleRate:rate channels:2];
    if (!stereo) return nil;
    [_engine connect:_bus to:eq format:stereo];
    [_engine connect:eq to:reverb format:stereo];
    [_engine connect:reverb to:chamber format:stereo];
    [_engine connect:chamber to:auditorium format:stereo];
    [_engine connect:auditorium to:output format:stereo];
    [self setWater:0 stone:0 hall:0];
    return self;
}
- (void)setWater:(float)amount stone:(float)stone hall:(float)hall {
    if (chamber.wetDryMix!=stone*100) chamber.wetDryMix=stone*100;
    if (auditorium.wetDryMix!=hall*100) auditorium.wetDryMix=hall*100;
    if (last==amount) return;
    last=amount;
    // Approximate the EAX UNDERWATER preset after distance and stereo pan.
    float mix=amount*level;
    eq.bands[0].gain=-30*mix;
    reverb.wetDryMix=30*mix;
}
@end
